//! FIEL sign-in for SAT applications behind `loginda.siat.sat.gob.mx` (WS-Fed/OAuth)
//! and `login.mat.sat.gob.mx` (OIDC). Each application may need its own sign-in.

use crate::observer::{CrawlEvent, CrawlPhase, RetryAction};
use crate::utils::click_when_ready;
use crate::Crawler;
use chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams;
use chromiumoxide::cdp::browser_protocol::page::{
    EventJavascriptDialogOpening, HandleJavaScriptDialogParams,
};
use chromiumoxide::Page;
use futures::StreamExt;
use reqwest::Url;
use std::error::Error;
use std::time::Duration;
use tokio::time::{sleep, timeout, Instant};

const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(90);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const REDIRECT_TIMEOUT: Duration = Duration::from_secs(60);
const STALLED_LOGIN_PAGE: Duration = Duration::from_secs(15);

/// Dismisses every JavaScript dialog on `page`. The legacy DyP application blocks on a
/// `confirm()` (RIF/PMS prompts) that would otherwise hang navigation.
pub(crate) async fn dismiss_dialogs(page: &Page) -> Result<(), Box<dyn Error>> {
    let mut dialogs = page
        .event_listener::<EventJavascriptDialogOpening>()
        .await?;
    let page = page.clone();
    tokio::spawn(async move {
        while let Some(dialog) = dialogs.next().await {
            tracing::info!(message = %dialog.message, "dismissing SAT dialog");
            if let Err(error) = page.execute(HandleJavaScriptDialogParams::new(false)).await {
                tracing::warn!(%error, "failed to dismiss SAT dialog");
            }
        }
    });
    Ok(())
}

/// Navigates without failing on slow SAT pages; callers poll for the state they need.
pub(crate) async fn navigate(page: &Page, url: &str) -> Result<(), Box<dyn Error>> {
    match timeout(NAVIGATION_TIMEOUT, page.goto(url)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => {
            tracing::warn!(%error, url, "navigation reported an error; continuing to poll");
            Ok(())
        }
        Err(_) => Err(format!("navigation to {url} timed out").into()),
    }
}

pub(crate) async fn current_host(page: &Page) -> Option<String> {
    let url = page.url().await.ok().flatten()?;
    Url::parse(&url).ok()?.host_str().map(str::to_owned)
}

fn is_login_host(host: &str) -> bool {
    host.starts_with("login") && host.ends_with(".sat.gob.mx")
}

/// Polls until the page host satisfies `accept`, returning it, or `None` on timeout.
async fn wait_for_host(
    page: &Page,
    limit: Duration,
    accept: impl Fn(&str) -> bool,
) -> Option<String> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(host) = current_host(page).await.filter(|host| accept(host)) {
            return Some(host);
        }
        sleep(POLL_INTERVAL).await;
    }
    None
}

pub(crate) async fn element_exists(page: &Page, id: &str) -> bool {
    page.evaluate(format!("!!document.getElementById('{id}')"))
        .await
        .ok()
        .and_then(|value| value.into_value::<bool>().ok())
        .unwrap_or(false)
}

/// Polls until the JavaScript expression evaluates to `true`.
pub(crate) async fn wait_for_script(page: &Page, expression: &str, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        let ready = page
            .evaluate(expression)
            .await
            .ok()
            .and_then(|value| value.into_value::<bool>().ok())
            .unwrap_or(false);
        if ready {
            return true;
        }
        sleep(POLL_INTERVAL).await;
    }
    false
}

pub(crate) async fn wait_for_element(page: &Page, id: &str, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if element_exists(page, id).await {
            return true;
        }
        sleep(POLL_INTERVAL).await;
    }
    false
}

/// Opens `target` and signs in with FIEL when SAT redirects to its login page.
/// Returns once the page is on `target`'s host.
pub(crate) async fn ensure_session(
    page: &Page,
    crawler: &Crawler,
    target: &str,
) -> Result<(), Box<dyn Error>> {
    let app_host = Url::parse(target)?
        .host_str()
        .ok_or("SAT application URL has no host")?
        .to_owned();
    navigate(page, target).await?;
    let landed = wait_for_host(page, REDIRECT_TIMEOUT, |host| {
        host == app_host || is_login_host(host)
    })
    .await
    .ok_or_else(|| format!("{target} did not load"))?;
    if landed == app_host {
        return Ok(());
    }

    crawler.emit(|| CrawlEvent::PhaseChanged {
        phase: CrawlPhase::Authenticating,
    });
    crawler
        .retry(
            RetryAction::AuthenticateDeclarations,
            || login_with_fiel(page, crawler, target, &app_host),
            2,
            1000,
        )
        .await
}

async fn login_with_fiel(
    page: &Page,
    crawler: &Crawler,
    target: &str,
    app_host: &str,
) -> Result<(), Box<dyn Error>> {
    if current_host(page)
        .await
        .is_some_and(|host| !is_login_host(&host))
    {
        navigate(page, target).await?;
        let landed = wait_for_host(page, REDIRECT_TIMEOUT, |host| {
            host == app_host || is_login_host(host)
        })
        .await;
        if landed.as_deref() == Some(app_host) {
            return Ok(());
        }
    }

    // loginda shows the CIEC form first; login.mat shows the FIEL form directly. The
    // e.firma button does nothing until the page's scripts bind it, so keep clicking.
    // With a live IdP session SAT may pass through login pages without a form (and
    // occasionally stall there); reopening the target continues the redirect chain.
    let deadline = Instant::now() + REDIRECT_TIMEOUT;
    let mut last_action = Instant::now();
    while !element_exists(page, "fileCertificate").await {
        if current_host(page).await.as_deref() == Some(app_host) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("SAT e.firma form did not load".into());
        }
        if element_exists(page, "buttonFiel").await {
            tracing::info!("switching SAT login to e.firma");
            let _ = page
                .evaluate("document.getElementById('buttonFiel').click()")
                .await;
            last_action = Instant::now();
        } else if last_action.elapsed() > STALLED_LOGIN_PAGE {
            tracing::info!("SAT login page stalled without a form; reopening the application");
            navigate(page, target).await?;
            last_action = Instant::now();
        }
        wait_for_element(page, "fileCertificate", Duration::from_secs(5)).await;
    }

    let credentials = &crawler.config.credentials;
    // Held until the function returns: the page reads the files when signing.
    let certificate = credentials
        .certificate
        .as_ref()
        .ok_or("FIEL login requires a certificate")?
        .materialize(".cer")?;
    let private_key = credentials
        .private_key
        .as_ref()
        .ok_or("FIEL login requires a private key")?
        .materialize(".key")?;

    tracing::info!(host = ?current_host(page).await, "uploading e.firma");
    for (selector, file) in [
        ("#fileCertificate", certificate.upload_path()),
        ("#filePrivateKey", private_key.upload_path()),
    ] {
        let input = page.find_element(selector).await?;
        page.execute(
            SetFileInputFilesParams::builder()
                .file(file)
                .backend_node_id(input.backend_node_id)
                .build()?,
        )
        .await?;
    }
    // The page reads both files asynchronously and fills the RFC from the certificate;
    // signing before that finishes fails as "invalid key or password".
    if !wait_for_script(
        page,
        "['rfc', 'txtCertificate', 'txtPrivateKey'].every(id => \
           (document.getElementById(id) || {}).value)",
        Duration::from_secs(30),
    )
    .await
    {
        return Err("SAT e.firma form did not accept the certificate and key files".into());
    }
    // A failed attempt leaves the previous password typed in.
    page.evaluate("document.getElementById('privateKeyPassword').value = ''")
        .await?;
    let password = page.find_element("#privateKeyPassword").await?;
    password.focus().await?;
    password.type_str(credentials.password.as_str()).await?;
    let typed: usize = page
        .evaluate("document.getElementById('privateKeyPassword').value.length")
        .await?
        .into_value()?;
    if typed != credentials.password.chars().count() {
        return Err(format!(
            "typed {typed} of {} private-key password characters",
            credentials.password.chars().count()
        )
        .into());
    }
    click_when_ready(page, "#submit").await?;

    if wait_for_host(page, REDIRECT_TIMEOUT, |host| host == app_host)
        .await
        .is_some()
    {
        tracing::info!(host = app_host, "SAT e.firma login successful");
        return Ok(());
    }

    let message: String = page
        .evaluate(
            "(() => { const e = document.getElementById('divError') \
               || document.getElementById('msgError'); \
               return e ? e.innerText.trim() : ''; })()",
        )
        .await
        .ok()
        .and_then(|value| value.into_value().ok())
        .unwrap_or_default();
    Err(format!(
        "SAT e.firma login failed: {}",
        if message.is_empty() {
            "no error message"
        } else {
            &message
        }
    )
    .into())
}
