use clap::{Parser, Subcommand};
use sat_crawler::{CrawlerFilters, LoginType};

#[derive(Parser)]
#[command(name = "sat-cli")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    Crawl {
        #[command(subcommand)]
        subcommand: CrawlCommands,
    },
    /// Parse a CFDI XML file or all XML files in a directory and output JSON.
    Parse {
        /// Path to a .xml file or a directory containing .xml files.
        path: String,
        /// Output compact JSON instead of pretty JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Save SAT credentials interactively.
    Config,
    /// Check environment and saved configuration.
    Doctor,
}

#[derive(Parser)]
pub struct CrawlArgs {
    #[arg(long)]
    pub username: Option<String>,
    #[arg(long)]
    pub password: Option<String>,
    #[arg(long)]
    pub crt: Option<String>,
    #[arg(long)]
    pub key: Option<String>,
    #[arg(long, value_parser = parse_login_type)]
    pub login_type: Option<LoginType>,
    /// Show the Chromium window instead of running headless.
    #[arg(long)]
    pub head: bool,
    /// Disable the Chromium sandbox (needed in some containers).
    #[arg(long)]
    pub no_sandbox: bool,
}

#[derive(Parser)]
pub struct DownloadFilterArgs {
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    start_date: Option<chrono::NaiveDate>,
    #[arg(long, value_parser = parse_date, value_name = "dd/mm/YYYY")]
    end_date: Option<chrono::NaiveDate>,
}

impl From<DownloadFilterArgs> for CrawlerFilters {
    fn from(filters: DownloadFilterArgs) -> Self {
        Self {
            start_date: filters.start_date,
            end_date: filters.end_date,
        }
    }
}

#[derive(Subcommand)]
pub enum CrawlCommands {
    ValidateCredentials {
        #[command(flatten)]
        args: CrawlArgs,
    },
    DownloadInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
    },
    DownloadIssuedInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
    },
    DownloadReceivedInvoices {
        #[command(flatten)]
        args: CrawlArgs,
        #[command(flatten)]
        filters: DownloadFilterArgs,
    },
    /// Download the Constancia de Situación Fiscal (CSF) PDF from SAT.
    DownloadCsf {
        #[command(flatten)]
        args: CrawlArgs,
    },
}

fn parse_login_type(value: &str) -> Result<LoginType, String> {
    if value.eq_ignore_ascii_case("ciec") {
        Ok(LoginType::Ciec)
    } else if value.eq_ignore_ascii_case("fiel") {
        Ok(LoginType::Fiel)
    } else {
        Err(format!(
            "invalid login type '{value}': expected 'ciec' or 'fiel'"
        ))
    }
}

fn parse_date(value: &str) -> Result<chrono::NaiveDate, String> {
    chrono::NaiveDate::parse_from_str(value, "%d/%m/%Y").map_err(|_| {
        format!("invalid date '{value}': expected dd/mm/YYYY (for example 01/01/2024)")
    })
}
