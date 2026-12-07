use crate::args::{CsfCommands, CsfParsePdfArgs, CsfScrapeArgs};
use sat_crawler::csf::{CsfClient, CsfClientError};
use sat_parser::csf::{parse_constancia, Constancia, CsfError, Taxpayer};
use serde::Serialize;
use std::error::Error;
use std::fs;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CsfCommandError {
    #[error("cannot read {path}: {source}")]
    ReadPdf {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Document(#[from] CsfError),
    #[error(transparent)]
    Client(#[from] CsfClientError),
}

pub async fn run(subcommand: CsfCommands) -> Result<(), Box<dyn Error>> {
    match subcommand {
        CsfCommands::Scrape(args) => {
            let taxpayer = scrape(&CsfClient::new()?, &args).await?;
            print_json(&taxpayer, args.compact)
        }
        CsfCommands::ParsePdf(args) => print_json(&parse_pdf(&args)?, args.compact),
    }
}

fn print_json(value: &impl Serialize, compact: bool) -> Result<(), Box<dyn Error>> {
    let json = if compact {
        serde_json::to_string(value)?
    } else {
        serde_json::to_string_pretty(value)?
    };
    println!("{json}");
    Ok(())
}

async fn scrape(client: &CsfClient, args: &CsfScrapeArgs) -> Result<Taxpayer, CsfCommandError> {
    if let Some(pdf) = &args.pdf {
        return Ok(client.fetch_from_pdf(&read_pdf(pdf)?).await?);
    }
    // clap's `requires` guarantees both are present when --pdf is absent.
    let (rfc, id_cif) = (
        args.rfc.as_deref().unwrap_or_default(),
        args.id_cif.as_deref().unwrap_or_default(),
    );
    Ok(client.fetch(rfc, id_cif).await?)
}

fn parse_pdf(args: &CsfParsePdfArgs) -> Result<Constancia, CsfCommandError> {
    Ok(parse_constancia(&read_pdf(&args.file)?)?)
}

fn read_pdf(pdf: &str) -> Result<Vec<u8>, CsfCommandError> {
    let path = crate::resolve_path(pdf).map_err(|source| CsfCommandError::ReadPdf {
        path: pdf.into(),
        source,
    })?;
    fs::read(&path).map_err(|source| CsfCommandError::ReadPdf { path, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use wiremock::matchers::query_param;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        args: CsfScrapeArgs,
    }

    fn parse(arguments: &[&str]) -> Result<CsfScrapeArgs, clap::Error> {
        TestCli::try_parse_from(std::iter::once("csf").chain(arguments.iter().copied()))
            .map(|cli| cli.args)
    }

    const MORAL_PAGE: &str = r#"<table><tbody class="ui-datatable-data ui-widget-content">
        <tr><td role="gridcell"><span>Denominación o Razón Social:</span></td><td>MI RAZON</td></tr>
        <tr><td role="gridcell"><span>Régimen:</span></td><td>Régimen General de Ley Personas Morales</td></tr>
        <tr><td role="gridcell"><span>Fecha de alta:</span></td><td>31-03-2001</td></tr>
    </tbody></table>"#;

    #[test]
    fn source_is_either_a_pdf_or_an_rfc_with_its_idcif() {
        assert!(parse(&["--pdf", "csf.pdf"]).is_ok());
        assert!(parse(&["--rfc", "DIM8701081LA", "--id-cif", "1"]).is_ok());

        assert!(parse(&[]).is_err());
        assert!(parse(&["--rfc", "DIM8701081LA"]).is_err());
        assert!(parse(&["--id-cif", "1"]).is_err());
        assert!(parse(&["--pdf", "csf.pdf", "--rfc", "DIM8701081LA", "--id-cif", "1"]).is_err());
    }

    #[tokio::test]
    async fn scrapes_by_rfc_and_idcif() {
        let server = MockServer::start().await;
        Mock::given(query_param("D3", "1904014102123_DIM8701081LA"))
            .respond_with(ResponseTemplate::new(200).set_body_string(MORAL_PAGE))
            .expect(1)
            .mount(&server)
            .await;
        let client = CsfClient::with_endpoint(&server.uri()).unwrap();
        let args = parse(&["--rfc", "DIM8701081LA", "--id-cif", "1904014102123"]).unwrap();

        let taxpayer = scrape(&client, &args).await.unwrap();

        assert_eq!(taxpayer.regimenes[0].regimen_id.as_deref(), Some("601"));
    }

    #[tokio::test]
    async fn unreadable_pdf_fails_without_contacting_sat() {
        let server = MockServer::start().await;
        let client = CsfClient::with_endpoint(&server.uri()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.pdf");
        let args = parse(&["--pdf", missing.to_str().unwrap()]).unwrap();

        assert!(matches!(
            scrape(&client, &args).await,
            Err(CsfCommandError::ReadPdf { .. })
        ));

        let not_pdf = directory.path().join("note.pdf");
        fs::write(&not_pdf, b"plain text").unwrap();
        let args = parse(&["--pdf", not_pdf.to_str().unwrap()]).unwrap();
        assert!(matches!(
            scrape(&client, &args).await,
            Err(CsfCommandError::Client(CsfClientError::Document(
                CsfError::Pdf(_)
            )))
        ));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn parse_pdf_reports_missing_and_non_pdf_files() {
        let directory = tempfile::tempdir().unwrap();
        let args = |path: &std::path::Path| CsfParsePdfArgs {
            file: path.to_str().unwrap().to_owned(),
            compact: false,
        };

        assert!(matches!(
            parse_pdf(&args(&directory.path().join("missing.pdf"))),
            Err(CsfCommandError::ReadPdf { .. })
        ));

        let not_pdf = directory.path().join("note.pdf");
        fs::write(&not_pdf, b"plain text").unwrap();
        assert!(matches!(
            parse_pdf(&args(&not_pdf)),
            Err(CsfCommandError::Document(CsfError::Pdf(_)))
        ));
    }
}
