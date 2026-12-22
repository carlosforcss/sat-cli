use crate::constants::LOGIN_URL;
use crate::observer::{CrawlEvent, CrawlPhase, RetryAction};
use crate::utils::{click_when_ready, create_tmp_file, do_sleep, solve_captcha};
use crate::Crawler;
use chromiumoxide::{Browser, Page};

pub async fn try_to_login(
    browser: &Browser,
    crawler: &Crawler,
) -> Result<Page, Box<dyn std::error::Error>> {
    let page = browser.new_page(LOGIN_URL).await?;
    page.wait_for_navigation().await?;
    do_sleep(1).await;
    page.wait_for_navigation().await?;

    // Set username
    tracing::info!("Getting element input#rfc");
    let rfc_input = page.find_element("#rfc").await?;
    rfc_input.focus().await?;
    rfc_input
        .type_str(crawler.config.credentials.username.as_str())
        .await?;

    // Set password
    tracing::info!("Getting element input#password");
    let password_input = page.find_element("input#password").await?;
    password_input.focus().await?;
    password_input
        .type_str(crawler.config.credentials.password.as_str())
        .await?;

    // Get the CAPTCHA image and submit it to the configured solver.
    tracing::info!("Getting element #divCaptcha img");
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

    tracing::info!("Filling CAPTCHA input");
    let captcha_input = page.find_element("input#userCaptcha").await?;
    captcha_input.focus().await?;
    captcha_input.type_str(&captcha_code).await?;
    // Diagnostic only: lengths and the CAPTCHA text, never the credential values.
    let typed: Vec<u64> = match page
        .evaluate(
            "['#rfc','input#password','input#userCaptcha'].map(s => document.querySelector(s).value.length)",
        )
        .await
    {
        Ok(result) => result.into_value().unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    tracing::debug!(
        captcha = %captcha_code,
        username_len = ?typed.first(),
        password_len = ?typed.get(1),
        captcha_len = ?typed.get(2),
        "login form filled"
    );

    tracing::info!("Submitting login form");
    let submit_button = page.find_element("input#submit").await?;
    submit_button.focus().await?;
    submit_button.click().await?;
    do_sleep(1).await;
    page.wait_for_navigation().await?;
    let page_url = page
        .url()
        .await?
        .ok_or_else(|| std::io::Error::other("browser page has no URL after login"))?;
    if page_url.contains("portalcfdi.facturaelectronica.sat.gob.mx") {
        tracing::info!("Credentials are valid");
        return Ok(page);
    }
    let err_message = match page.find_element("#msgError").await {
        Ok(error_element) => {
            let error_text = error_element.inner_text().await;
            let mut message = "Unknown error".to_string();
            if let Ok(Some(error_text)) = error_text {
                message = error_text;
            }
            tracing::info!(%message, "login failed");
            message
        }
        Err(_) => {
            tracing::info!("Login failed with unknown message");
            "Unknown error".to_string()
        }
    };

    Err(Box::new(std::io::Error::other(format!(
        "Login failed with message: {err_message}"
    ))))
}

pub async fn try_to_login_with_fiel(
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

    let page = browser.new_page(LOGIN_URL).await?;
    let submitted = submit_fiel_form(
        &page,
        &certificate.upload_path(),
        &private_key.upload_path(),
        crawler.config.credentials.password.as_str(),
    )
    .await;
    match submitted {
        Ok(()) => Ok(page),
        Err(error) => {
            // The next attempt opens a fresh tab; this one would linger with SAT's session.
            let _ = page.close().await;
            Err(error)
        }
    }
}

/// Fills SAT's e.firma form on `page` and submits it; `Ok` once the portal is reached.
async fn submit_fiel_form(
    page: &Page,
    certificate: &str,
    private_key: &str,
    password: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    page.wait_for_navigation().await?;

    tracing::info!("Switching to FIEL login");
    click_when_ready(page, "#buttonFiel").await?;
    page.wait_for_navigation().await?;

    tracing::info!("Uploading certificate (.cer)");
    let crt_input = page.find_element("#fileCertificate").await?;
    page.execute(
        chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams::builder()
            .file(certificate)
            .backend_node_id(crt_input.backend_node_id)
            .build()?,
    )
    .await?;
    tracing::info!("Uploading private key (.key)");

    let key_input = page.find_element("#filePrivateKey").await?;
    page.execute(
        chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams::builder()
            .file(private_key)
            .backend_node_id(key_input.backend_node_id)
            .build()?,
    )
    .await?;

    tracing::info!("Entering private key password");
    let password_input = page.find_element("#privateKeyPassword").await?;
    password_input.focus().await?;
    password_input.type_str(password).await?;

    tracing::info!("Submitting FIEL login");
    click_when_ready(page, "#submit").await?;
    do_sleep(5).await;
    page.wait_for_navigation().await?;

    let page_url = page
        .url()
        .await?
        .ok_or_else(|| std::io::Error::other("browser page has no URL after FIEL login"))?;
    if page_url.contains("portalcfdi.facturaelectronica.sat.gob.mx") {
        tracing::info!("FIEL login successful");
        return Ok(());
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
    tracing::info!(error = %err_message, "FIEL login failed");
    Err(Box::new(std::io::Error::other(format!(
        "FIEL login failed: {err_message}"
    ))))
}

pub async fn login(
    browser: &Browser,
    crawler: &Crawler,
) -> Result<Page, Box<dyn std::error::Error>> {
    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::Authenticating,
    });
    tracing::info!("Trying to login...");
    match crawler.config.credentials.login_type {
        crate::config::LoginType::Ciec => {
            crawler
                .retry(
                    RetryAction::Authenticate,
                    || try_to_login(browser, crawler),
                    3,
                    500,
                )
                .await
        }
        crate::config::LoginType::Fiel => {
            crawler
                .retry(
                    RetryAction::Authenticate,
                    || try_to_login_with_fiel(browser, crawler),
                    3,
                    500,
                )
                .await
        }
    }
}
