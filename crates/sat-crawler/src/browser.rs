//! A launched Chromium with everything that must outlive it: the CDP handler task and its
//! temporary profile directory. Ending a session closes Chromium, waits for it to exit (so
//! its helper processes go with it instead of turning into orphans) and only then deletes the
//! profile: deleting it while Chromium runs just makes Chromium write a new one that nothing
//! ever removes.

use std::error::Error;
use std::ops::Deref;
use std::path::Path;
use std::time::Duration;

use chromiumoxide::{Browser, BrowserConfig};
use futures::StreamExt;
use tempfile::TempDir;
use tokio::task::JoinHandle;

/// How long Chromium gets to exit after a polite close before it is killed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct BrowserSession {
    /// `None` once the session ended.
    inner: Option<Inner>,
}

struct Inner {
    browser: Browser,
    handler: JoinHandle<()>,
    profile: TempDir,
}

impl BrowserSession {
    /// Launches Chromium on a fresh temporary profile. `configure` sets everything but the
    /// profile directory.
    pub(crate) async fn launch(
        configure: impl FnOnce(&Path) -> chromiumoxide::browser::BrowserConfigBuilder,
    ) -> Result<Self, Box<dyn Error>> {
        let profile = tempfile::tempdir()?;
        let config: BrowserConfig = configure(profile.path()).build()?;
        let (browser, mut handler) = Browser::launch(config).await?;
        let handler = tokio::spawn(async move { while handler.next().await.is_some() {} });
        Ok(Self {
            inner: Some(Inner {
                browser,
                handler,
                profile,
            }),
        })
    }

    /// Closes Chromium, waits for it to exit and deletes its profile. Never fails: a run's
    /// result does not depend on how its browser went away.
    pub(crate) async fn close(mut self) {
        if let Some(inner) = self.inner.take() {
            inner.shut_down().await;
        }
    }
}

impl Inner {
    async fn shut_down(mut self) {
        let closed = tokio::time::timeout(CLOSE_TIMEOUT, async {
            self.browser.close().await.ok()?;
            self.browser.wait().await.ok()
        })
        .await;
        if !matches!(closed, Ok(Some(_))) {
            tracing::warn!("Chromium did not close in time; killing it");
            let _ = self.browser.kill().await;
            let _ = self.browser.wait().await;
        }
        self.handler.abort();
        let path = self.profile.path().to_owned();
        if let Err(error) = self.profile.close() {
            tracing::warn!(%error, path = %path.display(), "could not delete the Chromium profile");
        }
    }
}

impl Deref for BrowserSession {
    type Target = Browser;

    fn deref(&self) -> &Browser {
        &self.inner.as_ref().expect("session still open").browser
    }
}

impl Drop for BrowserSession {
    /// A session dropped without `close` (an early return, a cancelled crawl) still shuts
    /// down, in the background.
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => {
                    runtime.spawn(inner.shut_down());
                }
                Err(_) => tracing::warn!("no runtime to close Chromium; its profile may remain"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn launch() -> Option<BrowserSession> {
        match BrowserSession::launch(|profile| BrowserConfig::builder().user_data_dir(profile))
            .await
        {
            Ok(session) => Some(session),
            Err(error) => {
                eprintln!("skipping: no Chromium to launch ({error})");
                None
            }
        }
    }

    fn profile_and_pid(session: &mut BrowserSession) -> (std::path::PathBuf, u32) {
        let inner = session.inner.as_mut().unwrap();
        let pid = inner.browser.get_mut_child().unwrap().inner.id();
        (inner.profile.path().to_owned(), pid)
    }

    fn running(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[tokio::test]
    async fn closing_ends_chromium_and_deletes_its_profile() {
        let Some(mut session) = launch().await else {
            return;
        };
        session.new_page("about:blank").await.unwrap();
        let (profile, pid) = profile_and_pid(&mut session);
        assert!(
            profile.join("Default").exists(),
            "Chromium writes its profile"
        );

        session.close().await;

        assert!(!running(pid), "Chromium exited and was reaped");
        assert!(!profile.exists(), "profile deleted after Chromium exited");
    }

    #[tokio::test]
    async fn dropping_without_closing_still_cleans_up() {
        let Some(mut session) = launch().await else {
            return;
        };
        let (profile, pid) = profile_and_pid(&mut session);

        drop(session);
        for _ in 0..100 {
            if !profile.exists() && !running(pid) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("a dropped session left Chromium or its profile behind");
    }

    #[tokio::test]
    async fn click_when_ready_waits_for_a_button_the_page_renders_late() {
        let Some(session) = launch().await else {
            return;
        };
        // The button appears, is replaced once (as SAT's login page does), then stays.
        let html = "<body><script>\
            function add(){var b=document.createElement('button');b.id='go';\
            b.onclick=function(){document.title='clicked'};document.body.appendChild(b);return b}\
            setTimeout(function(){var b=add();setTimeout(function(){b.remove();add()},400)},600);\
            </script></body>";
        let page = session
            .new_page(format!("data:text/html,{}", html.replace('#', "%23")))
            .await
            .unwrap();

        crate::utils::click_when_ready(&page, "#go").await.unwrap();

        let mut title = String::new();
        for _ in 0..20 {
            title = page.get_title().await.unwrap().unwrap_or_default();
            if title == "clicked" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(title, "clicked");
        session.close().await;
    }
}
