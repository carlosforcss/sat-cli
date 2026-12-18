use crate::browser::BrowserSession;
use crate::constants::{
    ISSUED_INVOICES_URL, RECEIVED_INVOICES_URL, RECOVER_CFDI_URL, RECOVER_RI_TOKEN_URL,
    SAT_PORTAL_BASE_URL, VALIDATE_DOWNLOAD_URL,
};
use crate::crawls::steps::login::login;
use crate::events::{Invoice, InvoiceEvent};
use crate::observer::{CrawlEvent, CrawlPhase, CrawlProgress, InvoiceDirection, RetryAction};
use crate::utils::{
    apply_date_filter, build_http_client, do_sleep, get_all_date_filters, set_mx_date_format,
};
use crate::{Crawler, CrawlerResponse};
use chromiumoxide::element::Element;
use chromiumoxide::Page;
use chrono::Datelike;
use std::error::Error;

async fn set_date_field(
    page: &Page,
    text_selector: &str,
    value: &str,
    time_selectors: &[(&str, &str)],
) -> Result<(), Box<dyn Error>> {
    page.evaluate(format!(
        "{{ const e = document.querySelector('{text_selector}'); e.click(); e.value = '{value}'; }}"
    ))
    .await?;
    for (selector, v) in time_selectors {
        page.evaluate_expression(&format!(
            "document.querySelector('{selector}').value = '{v}'"
        ))
        .await?;
    }
    Ok(())
}

async fn cell_span_text(cell: &Element) -> String {
    match cell.find_element("span").await {
        Ok(el) => el.inner_text().await.ok().flatten().unwrap_or_default(),
        Err(_) => String::new(),
    }
}

fn normalize_invoice_type(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "ingreso" => "I",
        "egreso" => "E",
        "traslado" => "T",
        "pago" => "P",
        "nómina" | "nomina" => "N",
        _ => return raw.to_string(),
    }
    .to_string()
}

fn normalize_invoice_status(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "vigente" => "active",
        "cancelado" | "cancelada" => "cancelled",
        _ => return raw.to_string(),
    }
    .to_string()
}

fn extract_xml_token(onclick: &str) -> Option<String> {
    let prefix = "RecuperaCfdi.aspx?Datos=";
    let start = onclick.find(prefix)? + prefix.len();
    let rest = &onclick[start..];
    Some(rest[..rest.find('\'')?].to_string())
}

fn extract_pdf_token(onclick: &str) -> Option<String> {
    let start = onclick.find('\'')? + 1;
    let rest = &onclick[start..];
    Some(rest[..rest.find('\'')?].to_string())
}

pub(super) async fn validate_download(http_client: &reqwest::Client) -> Result<(), Box<dyn Error>> {
    let resp = http_client
        .post(VALIDATE_DOWNLOAD_URL)
        .json(&serde_json::json!({"id": 1}))
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(format!("validate_download HTTP {}: {}", status, text).into());
    }
    Ok(())
}

async fn download_xml(client: &reqwest::Client, token: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let resp = client
        .get(format!("{}?Datos={}", RECOVER_CFDI_URL, token))
        .send()
        .await?;
    let status = resp.status();
    let is_html = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.contains("text/html"))
        .unwrap_or(false);
    let bytes = resp.bytes().await?;
    if !status.is_success() {
        let body = String::from_utf8_lossy(&bytes);
        return Err(format!("XML download HTTP {}: {}", status, body).into());
    }
    if is_html {
        let preview = String::from_utf8_lossy(&bytes);
        return Err(format!(
            "XML download returned HTML error page: {}",
            &preview[..preview.len().min(300)]
        )
        .into());
    }
    Ok(bytes.to_vec())
}

async fn download_pdf(client: &reqwest::Client, token: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let resp = client
        .post(RECOVER_RI_TOKEN_URL)
        .json(&serde_json::json!({"datos": token}))
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(format!("PDF token exchange HTTP {}: {}", status, text).into());
    }
    let body: serde_json::Value = serde_json::from_str(&text)?;
    // The server returns the full relative URL in "d", e.g.
    // "RepresentacionImpresa.aspx?Datos=<encoded_token>"
    let rel_url = body
        .get("d")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("PDF token response missing 'd': {}", text))?;
    let url = format!("{}/{}", SAT_PORTAL_BASE_URL, rel_url);

    let resp = client.get(&url).send().await?;
    let status = resp.status();
    let is_html = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.contains("text/html"))
        .unwrap_or(false);
    let bytes = resp.bytes().await?;
    if !status.is_success() {
        let body = String::from_utf8_lossy(&bytes);
        return Err(format!("PDF download HTTP {}: {}", status, body).into());
    }
    if is_html {
        let preview = String::from_utf8_lossy(&bytes);
        return Err(format!(
            "PDF download returned HTML error page: {}",
            &preview[..preview.len().min(300)]
        )
        .into());
    }
    Ok(bytes.to_vec())
}

async fn filter_by_date(
    page: &Page,
    start_date: &str,
    end_date: &str,
) -> Result<(), Box<dyn Error>> {
    page.goto(ISSUED_INVOICES_URL).await?;
    page.wait_for_navigation().await?;
    do_sleep(5).await;

    // Use JS click to bypass Bootstrap's absolute-positioned radio hit-test offset
    page.evaluate("document.querySelector('#ctl00_MainContent_RdoFechas').click()")
        .await?;
    do_sleep(1).await;

    set_date_field(
        page,
        "#ctl00_MainContent_CldFechaInicial2_Calendario_text",
        start_date,
        &[
            ("#ctl00_MainContent_CldFechaInicial2_DdlHora", "0"),
            ("#ctl00_MainContent_CldFechaInicial2_DdlMinuto", "0"),
            ("#ctl00_MainContent_CldFechaInicial2_DdlSegundo", "0"),
        ],
    )
    .await?;
    set_date_field(
        page,
        "#ctl00_MainContent_CldFechaFinal2_Calendario_text",
        end_date,
        &[
            ("#ctl00_MainContent_CldFechaFinal2_DdlHora", "23"),
            ("#ctl00_MainContent_CldFechaFinal2_DdlMinuto", "59"),
            ("#ctl00_MainContent_CldFechaFinal2_DdlSegundo", "59"),
        ],
    )
    .await?;
    page.evaluate("document.querySelector('#ctl00_MainContent_BtnBusqueda').click()")
        .await?;
    do_sleep(5).await;
    Ok(())
}

/// An invoice row of the result table: its cells and the Folio Fiscal in the first one.
struct InvoiceRow {
    cells: Vec<Element>,
    uuid: String,
}

/// Reads the Folio Fiscal of a result row. `None` for rows that are not invoices: hidden
/// rows and the header.
async fn read_invoice_row(row: Element) -> Result<Option<InvoiceRow>, Box<dyn Error>> {
    let row_style = row
        .attribute("style")
        .await
        .map_err(|e| format!("row attribute 'style': {e}"))?
        .unwrap_or_default();
    if row_style.contains("display: none") || row_style.contains("display:none") {
        return Ok(None);
    }

    let cells = row
        .find_elements(":scope > td")
        .await
        .map_err(|e| format!("row find_elements ':scope > td': {e}"))?;
    if cells.len() < 13 {
        return Ok(None);
    }

    let uuid = cells[0]
        .find_element("input.ListaFolios")
        .await
        .map_err(|e| format!("cells[0] find_element 'input.ListaFolios': {e}"))?
        .attribute("value")
        .await
        .map_err(|e| format!("'input.ListaFolios' attribute 'value': {e}"))?
        .unwrap_or_default();
    Ok(Some(InvoiceRow { cells, uuid }))
}

/// Whether a row's Folio Fiscal is the requested one (`wanted` is already normalised).
fn row_matches(row_uuid: &str, wanted: &str) -> bool {
    row_uuid.trim().eq_ignore_ascii_case(wanted)
}

async fn process_invoice_row(
    crawler: &Crawler,
    row: InvoiceRow,
    http_client: &reqwest::Client,
) -> Result<(), Box<dyn Error>> {
    let InvoiceRow { cells, uuid } = row;
    let fiscal_id = cell_span_text(&cells[1]).await;
    let issuer_tax_id = cell_span_text(&cells[2]).await;
    let issuer_name = cell_span_text(&cells[3]).await;
    let receiver_tax_id = cell_span_text(&cells[4]).await;
    let receiver_name = cell_span_text(&cells[5]).await;
    let issued_at = cell_span_text(&cells[6]).await;
    let certified_at = cell_span_text(&cells[7]).await;
    let total = cell_span_text(&cells[9]).await;
    let invoice_type = normalize_invoice_type(&cell_span_text(&cells[10]).await);
    let invoice_status = normalize_invoice_status(&cell_span_text(&cells[12]).await);
    let invoice = Invoice {
        uuid: uuid.clone(),
        fiscal_id,
        issuer_tax_id,
        issuer_name,
        receiver_tax_id,
        receiver_name,
        issued_at: issued_at.clone(),
        certified_at,
        total,
        invoice_type,
        invoice_status,
    };
    crawler.emit(|| CrawlEvent::Progress {
        progress: CrawlProgress::InvoiceDiscovered {
            invoice: Box::new(invoice.clone()),
        },
    });
    tracing::info!(
        uuid = %invoice.uuid,
        invoice_type = %invoice.invoice_type,
        status = %invoice.invoice_status,
        "discovered invoice"
    );

    let should_download = match &crawler.event_handler {
        Some(handler) => handler.should_download(&invoice).await,
        None => true,
    };
    if !should_download {
        if let Some(handler) = &crawler.event_handler {
            handler
                .on_invoice_event(InvoiceEvent::Skipped { invoice })
                .await;
        }
        return Ok(());
    }

    let xml_token = match cells[0].find_element("#BtnDescarga").await {
        Ok(btn) => btn
            .attribute("onclick")
            .await
            .ok()
            .flatten()
            .and_then(|oc| extract_xml_token(&oc)),
        Err(_) => None,
    };
    let pdf_token = match cells[0].find_element("#BtnRI").await {
        Ok(btn) => btn
            .attribute("onclick")
            .await
            .ok()
            .flatten()
            .and_then(|oc| extract_pdf_token(&oc)),
        Err(_) => None,
    };

    let (xml_result, pdf_result) = tokio::join!(
        async {
            match xml_token {
                Some(token) => Some(download_xml(http_client, &token).await),
                None => None,
            }
        },
        async {
            match pdf_token {
                Some(token) => Some(download_pdf(http_client, &token).await),
                None => None,
            }
        },
    );

    let xml_event = match xml_result {
        Some(Ok(content)) => InvoiceEvent::XmlDownloaded {
            invoice: invoice.clone(),
            content,
        },
        Some(Err(e)) => InvoiceEvent::XmlDownloadFailed {
            invoice: invoice.clone(),
            error: e.to_string(),
        },
        None => InvoiceEvent::XmlDownloadFailed {
            invoice: invoice.clone(),
            error: "No XML token found".to_string(),
        },
    };
    let pdf_event = match pdf_result {
        Some(Ok(content)) => InvoiceEvent::PdfDownloaded {
            invoice: invoice.clone(),
            content,
        },
        Some(Err(e)) => InvoiceEvent::PdfDownloadFailed {
            invoice: invoice.clone(),
            error: e.to_string(),
        },
        None => InvoiceEvent::PdfDownloadFailed {
            invoice: invoice.clone(),
            error: "No PDF token found".to_string(),
        },
    };
    if let Some(handler) = &crawler.event_handler {
        handler.on_invoice_event(xml_event).await;
        handler.on_invoice_event(pdf_event).await;
    }

    Ok(())
}

/// Downloads the invoices listed in the result table, page by page, and returns how many
/// it processed.
///
/// With `wanted` (a normalised Folio Fiscal) only rows for that UUID are processed, the
/// invoice is reported with `wanted` as its UUID, and a row that cannot be read fails the
/// call: a lookup must not mistake an unreadable row for a missing invoice. The date crawls
/// pass `None`, log such rows and carry on.
pub async fn download_current_page_invoices(
    crawler: &Crawler,
    page: &Page,
    wanted: Option<&str>,
) -> Result<usize, Box<dyn Error>> {
    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::DownloadingInvoices,
    });
    tracing::info!("downloading invoice metadata from current page");

    let num_pages: u64 = page
        .evaluate(
            "document.querySelectorAll('#ctl00_MainContent_pageNavPosition li[id^=\"pg\"]').length",
        )
        .await?
        .into_value()
        .unwrap_or(0);
    let num_pages = num_pages.max(1);
    tracing::info!(num_pages, "found invoice result pages");
    let mut processed = 0;
    for page_num in 1..=num_pages {
        crawler.emit(|| CrawlEvent::Progress {
            progress: CrawlProgress::PageStarted {
                current: page_num,
                total: num_pages,
            },
        });
        if num_pages > 1 {
            tracing::info!(
                page = page_num,
                total = num_pages,
                "navigating invoice result page"
            );
            page.evaluate(format!(
                "try {{ pager.showPage({}); }} catch(e) {{}}",
                page_num
            ))
            .await?;
            do_sleep(2).await;
        }

        // Rebuild the HTTP client with the browser's current cookies before each
        // batch of rows — the browser refreshes session tokens as it navigates,
        // and the SAT portal will reject a stale reqwest session with 401 / TCP RST.
        let http_client = build_http_client(page.get_cookies().await?)?;

        let listed_rows = page
            .find_elements("#ctl00_MainContent_tblResult tbody tr")
            .await?;
        tracing::info!(
            page = page_num,
            count = listed_rows.len(),
            "found invoice rows"
        );
        let listed = listed_rows.len();
        let mut invoice_rows = Vec::with_capacity(listed);
        for row in listed_rows {
            match read_invoice_row(row).await {
                Ok(Some(row)) => match wanted {
                    None => invoice_rows.push(row),
                    Some(wanted) if row_matches(&row.uuid, wanted) => {
                        invoice_rows.push(InvoiceRow {
                            uuid: wanted.to_string(),
                            ..row
                        })
                    }
                    Some(_) => tracing::debug!(
                        uuid = %row.uuid,
                        "ignoring result row of another folio fiscal"
                    ),
                },
                Ok(None) => {}
                Err(error) if wanted.is_some() => return Err(error),
                Err(error) => tracing::error!(%error, "failed to process invoice row"),
            }
        }
        crawler.emit(|| CrawlEvent::Progress {
            progress: CrawlProgress::InvoicesFound {
                page: page_num,
                count: if wanted.is_some() {
                    invoice_rows.len()
                } else {
                    listed
                },
            },
        });

        for row in invoice_rows {
            match process_invoice_row(crawler, row, &http_client).await {
                Ok(()) => processed += 1,
                Err(error) if wanted.is_some() => return Err(error),
                Err(error) => tracing::error!(%error, "failed to process invoice row"),
            }
        }
    }
    Ok(processed)
}

async fn download_issued_invoices(
    crawler: &Crawler,
    page: &Page,
    http_client: &reqwest::Client,
) -> Result<(), Box<dyn Error>> {
    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::QueryingIssuedInvoices,
    });
    tracing::info!("downloading issued invoices");
    if let Err(error) = validate_download(http_client).await {
        tracing::error!(%error, "invoice download validation failed");
    }
    let ranges = apply_date_filter(get_all_date_filters(), &crawler.filters);
    for (range_start, range_end) in ranges {
        let year = range_start.year();
        let start_month = range_start.month();
        let end_month = range_end.month();

        for month in (start_month..=end_month).rev() {
            let month_start = if month == start_month {
                range_start
            } else {
                chrono::NaiveDate::from_ymd_opt(year, month, 1).unwrap()
            };
            let month_end = if month == end_month {
                range_end
            } else {
                chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)
                    .unwrap()
                    .pred_opt()
                    .unwrap()
            };
            crawler.emit(|| CrawlEvent::PhaseChanged {
                phase: CrawlPhase::QueryingIssuedInvoices,
            });
            crawler.emit(|| CrawlEvent::Progress {
                progress: CrawlProgress::DateRangeStarted {
                    direction: InvoiceDirection::Issued,
                    start: month_start,
                    end: month_end,
                },
            });

            let start_date = set_mx_date_format(month_start);
            let end_date = set_mx_date_format(month_end);
            tracing::info!(
                month,
                year,
                start = %start_date,
                end = %end_date,
                "processing issued invoices"
            );
            match crawler
                .retry(
                    RetryAction::FilterIssuedInvoices,
                    || filter_by_date(page, &start_date, &end_date),
                    3,
                    500,
                )
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(
                        month,
                        year,
                        %error,
                        "failed to filter issued invoices"
                    );
                    continue;
                }
            }
            match crawler
                .retry(
                    RetryAction::DownloadIssuedInvoicePage,
                    || download_current_page_invoices(crawler, page, None),
                    3,
                    500,
                )
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(
                        month,
                        year,
                        %error,
                        "failed to download issued invoices"
                    );
                    continue;
                }
            }
        }
    }
    Ok(())
}

async fn filter_by_year_month(page: &Page, year: u32, month: u32) -> Result<(), Box<dyn Error>> {
    tracing::info!(month, year, "navigating to received invoices page");

    // Use JS click to bypass Bootstrap's absolute-positioned radio hit-test offset
    page.evaluate("document.querySelector('#ctl00_MainContent_RdoFechas').click()")
        .await?;
    do_sleep(1).await;

    page.evaluate(format!(
        "document.querySelector('#DdlAnio').value = '{}'; ValidateYear();",
        year
    ))
    .await?;

    page.evaluate(format!(
        "document.querySelector('#ctl00_MainContent_CldFecha_DdlMes').value = '{}'; asignaDia();",
        month
    ))
    .await?;

    page.evaluate("document.querySelector('#ctl00_MainContent_BtnBusqueda').click()")
        .await?;
    do_sleep(1).await;
    Ok(())
}

async fn download_received_invoices(
    crawler: &Crawler,
    page: &Page,
    http_client: &reqwest::Client,
) -> Result<(), Box<dyn Error>> {
    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::QueryingReceivedInvoices,
    });
    tracing::info!("downloading received invoices");
    if let Err(error) = validate_download(http_client).await {
        tracing::error!(%error, "invoice download validation failed");
    }
    let ranges = apply_date_filter(get_all_date_filters(), &crawler.filters);

    page.wait_for_navigation().await?;
    do_sleep(1).await;
    for (start_parsed, end_parsed) in ranges {
        let year = start_parsed.year() as u32;
        let start_month = start_parsed.month();
        let end_month = end_parsed.month();

        page.goto(RECEIVED_INVOICES_URL).await?;

        for month in (start_month..=end_month).rev() {
            let month_start = if month == start_month {
                start_parsed
            } else {
                chrono::NaiveDate::from_ymd_opt(year as i32, month, 1).unwrap()
            };
            let month_end = if month == end_month {
                end_parsed
            } else {
                chrono::NaiveDate::from_ymd_opt(year as i32, month + 1, 1)
                    .unwrap()
                    .pred_opt()
                    .unwrap()
            };
            crawler.emit(|| CrawlEvent::PhaseChanged {
                phase: CrawlPhase::QueryingReceivedInvoices,
            });
            crawler.emit(|| CrawlEvent::Progress {
                progress: CrawlProgress::DateRangeStarted {
                    direction: InvoiceDirection::Received,
                    start: month_start,
                    end: month_end,
                },
            });
            tracing::info!(month, year, "processing received invoices");
            match crawler
                .retry(
                    RetryAction::FilterReceivedInvoices,
                    || filter_by_year_month(page, year, month),
                    3,
                    500,
                )
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(
                        month,
                        year,
                        %error,
                        "failed to filter received invoices"
                    );
                    continue;
                }
            };
            match crawler
                .retry(
                    RetryAction::DownloadReceivedInvoicePage,
                    || download_current_page_invoices(crawler, page, None),
                    3,
                    500,
                )
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(
                        month,
                        year,
                        %error,
                        "failed to download received invoices"
                    );
                    continue;
                }
            };
        }
    }
    Ok(())
}

/// Launches Chromium and logs in. The caller closes the returned session once done with it.
pub(super) async fn setup_browser_and_login(
    crawler: &Crawler,
) -> Result<(BrowserSession, Page, reqwest::Client), Box<dyn Error>> {
    let browser = crawler.build_browser().await?;
    let logged_in = async {
        let page = login(&browser, crawler).await?;
        let cookies = page.get_cookies().await?;
        let http_client = build_http_client(cookies)?;
        Ok::<_, Box<dyn Error>>((page, http_client))
    }
    .await;
    match logged_in {
        Ok((page, http_client)) => Ok((browser, page, http_client)),
        Err(error) => {
            browser.close().await;
            Err(error)
        }
    }
}

pub async fn run_download_invoices_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    tracing::info!("Starting download invoices crawler");
    let (browser, page, http_client) = setup_browser_and_login(crawler).await?;
    let result = async {
        download_received_invoices(crawler, &page, &http_client).await?;
        download_issued_invoices(crawler, &page, &http_client).await
    }
    .await;
    browser.close().await;
    result?;
    Ok(CrawlerResponse {
        message: "Invoices downloaded successfully".to_string(),
    })
}

pub async fn run_download_issued_invoices_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    tracing::info!("Starting download issued invoices crawler");
    let (browser, page, http_client) = setup_browser_and_login(crawler).await?;
    let result = download_issued_invoices(crawler, &page, &http_client).await;
    browser.close().await;
    result?;
    Ok(CrawlerResponse {
        message: "Issued invoices downloaded successfully".to_string(),
    })
}

pub async fn run_download_received_invoices_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn Error>> {
    tracing::info!("Starting download received invoices crawler");
    let (browser, page, http_client) = setup_browser_and_login(crawler).await?;
    let result = download_received_invoices(crawler, &page, &http_client).await;
    browser.close().await;
    result?;
    Ok(CrawlerResponse {
        message: "Received invoices downloaded successfully".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::row_matches;

    #[test]
    fn rows_match_the_requested_uuid_in_any_case_and_only_it() {
        let wanted = "1A2B3C4D-0000-4ABC-8DEF-0123456789AB";

        assert!(row_matches("1A2B3C4D-0000-4ABC-8DEF-0123456789AB", wanted));
        assert!(row_matches("1a2b3c4d-0000-4abc-8def-0123456789ab", wanted));
        assert!(row_matches(
            " 1a2b3c4d-0000-4abc-8def-0123456789ab\n",
            wanted
        ));
        assert!(!row_matches("1A2B3C4D-0000-4ABC-8DEF-0123456789AC", wanted));
        assert!(!row_matches("", wanted));
        assert!(!row_matches(
            "1A2B3C4D-0000-4ABC-8DEF-0123456789AB-2",
            wanted
        ));
    }
}
