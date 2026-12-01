use crate::crawls::steps::login::login;
use crate::{Crawler, CrawlerResponse};
use futures::StreamExt;

pub async fn run_validate_credentials_crawler(
    crawler: &Crawler,
) -> Result<CrawlerResponse, Box<dyn std::error::Error>> {
    crawler
        .logger
        .info("Starting credential validation crawler");

    let (browser, mut handler) = crawler.build_browser().await?;
    tokio::spawn(async move { while handler.next().await.is_some() {} });

    crawler.logger.info("Browser launched; navigating to login");
    login(&browser, crawler).await?;
    crawler.logger.info("Login successful");

    Ok(CrawlerResponse {
        message: "Credentials are valid".to_string(),
    })
}
