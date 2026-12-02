use crate::args::{CsfCommands, CsfScrapeArgs};
use sat_crawler::csf::{CsfClient, CsfError, Taxpayer};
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
    Csf(#[from] CsfError),
}

pub async fn run(subcommand: CsfCommands) -> Result<(), Box<dyn Error>> {
    match subcommand {
        CsfCommands::Scrape(args) => {
            let taxpayer = scrape(&CsfClient::new()?, &args).await?;
            let json = if args.compact {
                serde_json::to_string(&taxpayer)?
            } else {
                serde_json::to_string_pretty(&taxpayer)?
            };
            println!("{json}");
            Ok(())
        }
    }
}

async fn scrape(client: &CsfClient, args: &CsfScrapeArgs) -> Result<Taxpayer, CsfCommandError> {
    if let Some(pdf) = &args.pdf {
        let path = crate::resolve_path(pdf).map_err(|source| CsfCommandError::ReadPdf {
            path: pdf.into(),
            source,
        })?;
        let bytes = fs::read(&path).map_err(|source| CsfCommandError::ReadPdf { path, source })?;
        return Ok(client.fetch_from_pdf(&bytes).await?);
    }
    // clap's `requires` guarantees both are present when --pdf is absent.
    let (rfc, id_cif) = (
        args.rfc.as_deref().unwrap_or_default(),
        args.id_cif.as_deref().unwrap_or_default(),
    );
    Ok(client.fetch(rfc, id_cif).await?)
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
            Err(CsfCommandError::Csf(CsfError::Pdf(_)))
        ));
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}
