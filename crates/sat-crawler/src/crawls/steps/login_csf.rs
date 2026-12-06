use super::login_portal::{element_exists, wait_for_element};
use crate::config::LoginType;
use crate::constants::CSF_LOGIN_URL;
use crate::observer::{CrawlEvent, CrawlPhase, RetryAction};
use crate::utils::{create_tmp_file, do_sleep, solve_captcha};
use crate::Crawler;
use chromiumoxide::{Browser, Page};
use std::time::Duration;
use tokio::time::Instant;

/// How long SAT's login pages get to show the e.firma form.
const FIEL_FORM_TIMEOUT: Duration = Duration::from_secs(45);

/// Opens SAT's e.firma sign-in form.
///
/// SAT serves that form only to a browser that arrives from its login page: opening the
/// form's own URL answers an empty page. So this opens the login page (CIEC by default) and
/// uses its "e.firma" button, clicking again while the form has not appeared (the button's
/// handler is attached by a script that can run after the page reports it has loaded).
async fn open_fiel_form(browser: &Browser) -> Result<Page, Box<dyn std::error::Error>> {
    let page = browser.new_page(CSF_LOGIN_URL).await?;
    page.wait_for_navigation().await?;

    let deadline = Instant::now() + FIEL_FORM_TIMEOUT;
    while !element_exists(&page, "fileCertificate").await {
        if Instant::now() >= deadline {
            return Err("SAT did not show the e.firma sign-in form".into());
        }
        if element_exists(&page, "buttonFiel").await {
            tracing::info!("CSF FIEL login: switching SAT login to e.firma");
            let _ = page
                .evaluate("document.getElementById('buttonFiel').click()")
                .await;
        }
        wait_for_element(&page, "fileCertificate", Duration::from_secs(5)).await;
    }
    Ok(page)
}

async fn try_to_login_csf(
    browser: &Browser,
    crawler: &Crawler,
) -> Result<Page, Box<dyn std::error::Error>> {
    let page = browser.new_page(CSF_LOGIN_URL).await?;
    page.wait_for_navigation().await?;
    do_sleep(1).await;
    // Second wait — SAT pages often have late JS init (matches existing CFDI login pattern)
    page.wait_for_navigation().await?;
    do_sleep(1).await;

    tracing::info!("CSF login: filling RFC");
    let rfc_input = page.find_element("input[name='Ecom_User_ID']").await?;
    rfc_input.focus().await?;
    rfc_input
        .type_str(crawler.config.credentials.username.as_str())
        .await?;

    tracing::info!("CSF login: filling password");
    let password_input = page.find_element("input[name='Ecom_Password']").await?;
    password_input.focus().await?;
    password_input
        .type_str(crawler.config.credentials.password.as_str())
        .await?;

    tracing::info!("CSF login: solving CAPTCHA");
    let img_captcha = page.find_element("#divCaptcha img").await?;
    let img_src_content = img_captcha
        .attribute("src")
        .await?
        .ok_or_else(|| std::io::Error::other("CAPTCHA image has no src attribute"))?;
    let img_base64 = img_src_content.replace("data:image/jpeg;base64,", "");
    let img_tmp_file = create_tmp_file(&img_base64)?;
    let img_tmp_path = img_tmp_file
        .path()
        .to_str()
        .ok_or_else(|| std::io::Error::other("temporary CAPTCHA path is not UTF-8"))?;
    let captcha_code = solve_captcha(img_tmp_path).await?;

    tracing::info!("CSF login: filling CAPTCHA");
    let captcha_input = page.find_element("input#userCaptcha").await?;
    captcha_input.focus().await?;
    captcha_input.type_str(&captcha_code).await?;

    tracing::info!("CSF login: submitting form");
    let submit_button = page.find_element("input#submit").await?;
    submit_button.focus().await?;
    submit_button.click().await?;
    do_sleep(1).await;
    page.wait_for_navigation().await?;

    let page_url = page.url().await?.unwrap_or_default();
    tracing::info!("CSF login form submitted");

    if !page_url.contains("/nidp/app/login") {
        tracing::info!("CSF login successful");
        return Ok(page);
    }

    let err_message = match page.find_element("#msgError").await {
        Ok(el) => el
            .inner_text()
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "Unknown error".to_string()),
        Err(_) => "Unknown error".to_string(),
    };
    tracing::info!(error = %err_message, "CSF login failed");

    Err(Box::new(std::io::Error::other(format!(
        "CSF login failed: {err_message}"
    ))))
}

async fn try_to_login_csf_with_fiel(
    browser: &Browser,
    crawler: &Crawler,
) -> Result<Page, Box<dyn std::error::Error>> {
    // Held until the function returns: the browser reads the files when the form is submitted.
    let certificate = crawler
        .config
        .credentials
        .certificate
        .as_ref()
        .ok_or("FIEL login requires a certificate")?
        .materialize(".cer")?;
    let private_key = crawler
        .config
        .credentials
        .private_key
        .as_ref()
        .ok_or("FIEL login requires a private key")?
        .materialize(".key")?;

    let page = open_fiel_form(browser).await?;

    tracing::info!("CSF FIEL login: uploading certificate (.cer)");
    let crt_input = page.find_element("#fileCertificate").await?;
    page.execute(
        chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams::builder()
            .file(certificate.upload_path())
            .backend_node_id(crt_input.backend_node_id)
            .build()?,
    )
    .await?;

    tracing::info!("CSF FIEL login: uploading private key (.key)");
    let key_input = page.find_element("#filePrivateKey").await?;
    page.execute(
        chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams::builder()
            .file(private_key.upload_path())
            .backend_node_id(key_input.backend_node_id)
            .build()?,
    )
    .await?;

    tracing::info!("CSF FIEL login: entering private key password");
    let password_input = page.find_element("#privateKeyPassword").await?;
    password_input.focus().await?;
    password_input
        .type_str(crawler.config.credentials.password.as_str())
        .await?;

    tracing::info!("CSF FIEL login: submitting form");
    page.find_element("#submit").await?.click().await?;
    do_sleep(5).await;
    page.wait_for_navigation().await?;

    let page_url = page.url().await?.unwrap_or_default();
    tracing::info!("CSF FIEL login form submitted");

    // Success when we've left the nidp login domain
    if !page_url.contains("login.siat.sat.gob.mx/nidp") {
        tracing::info!("CSF FIEL login successful");
        return Ok(page);
    }

    let err_message = match page.find_element("#divError").await {
        Ok(el) => el
            .inner_text()
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "Unknown error".to_string()),
        Err(_) => "Unknown error".to_string(),
    };
    tracing::info!(error = %err_message, "CSF FIEL login failed");

    Err(Box::new(std::io::Error::other(format!(
        "CSF FIEL login failed: {err_message}"
    ))))
}

pub async fn login_csf(
    browser: &Browser,
    crawler: &Crawler,
) -> Result<Page, Box<dyn std::error::Error>> {
    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::Authenticating,
    });
    tracing::info!("CSF: attempting login...");
    match crawler.config.credentials.login_type {
        LoginType::Ciec => {
            crawler
                .retry(
                    RetryAction::AuthenticateCsf,
                    || try_to_login_csf(browser, crawler),
                    3,
                    500,
                )
                .await
        }
        LoginType::Fiel => {
            crawler
                .retry(
                    RetryAction::AuthenticateCsf,
                    || try_to_login_csf_with_fiel(browser, crawler),
                    3,
                    500,
                )
                .await
        }
    }
}
