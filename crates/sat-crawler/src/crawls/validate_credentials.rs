use crate::crawls::steps::login::login;
use crate::{Crawler, CrawlerResponse};

pub async fn run_validate_credentials_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn std::error::Error>> {
    tracing::info!("Starting credential validation crawler");

    let browser = crawler.build_browser().await?;
    tracing::info!("Browser launched; navigating to login");
    let result = login(&browser, crawler).await.map(|_| {
        tracing::info!("Login successful");
        CrawlerResponse {
            message: "Credentials are valid".to_string(),
        }
    });
    browser.close().await;
    result
}
