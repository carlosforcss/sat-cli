mod args;
mod cfdi_status_command;
mod config_store;
mod crawl_observer;
mod csf_command;
mod declarations_command;
mod handlers;
mod mass_download_command;
mod mass_download_package;
mod mass_download_store;
mod parse_command;

use args::{Cli, Commands, CrawlArgs, CrawlCommands};
use clap::Parser;
use crawl_observer::CliCrawlObserver;
use sat_crawler::{
    Crawler, CrawlerConfig, CrawlerFilters, CrawlerOptions, CrawlerType, Credentials,
    DeclarationFilters, FielSource, InvoiceLookup, LoginType,
};
use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor => run_doctor(),
        Commands::Config => run_config(),
        Commands::Parse { path, compact } => {
            parse_command::run(&resolve_path(&path)?, compact)?;
            Ok(())
        }
        Commands::Csf { subcommand } => csf_command::run(subcommand).await,
        Commands::CfdiStatus(args) => cfdi_status_command::run(args).await,
        Commands::Declarations { subcommand } => declarations_command::run(subcommand),
        Commands::MassDownload { subcommand } => mass_download_command::run(subcommand).await,
        Commands::Crawl { subcommand } => match subcommand {
            CrawlCommands::ValidateCredentials { args } => {
                run_crawl_command(CrawlerType::ValidateCredentials, args, None).await
            }
            CrawlCommands::DownloadInvoices {
                args,
                filters,
                lookup,
            } => {
                let lookups = lookup.into_lookups();
                if lookups.is_empty() {
                    run_crawl_command(CrawlerType::DownloadInvoices, args, Some(filters.into()))
                        .await
                } else {
                    run_invoice_lookup_command(args, lookups).await
                }
            }
            CrawlCommands::DownloadIssuedInvoices { args, filters } => {
                run_crawl_command(
                    CrawlerType::DownloadIssuedInvoices,
                    args,
                    Some(filters.into()),
                )
                .await
            }
            CrawlCommands::DownloadReceivedInvoices { args, filters } => {
                run_crawl_command(
                    CrawlerType::DownloadReceivedInvoices,
                    args,
                    Some(filters.into()),
                )
                .await
            }
            CrawlCommands::DownloadCsf { args } => run_csf_command(args).await,
            CrawlCommands::DownloadDeclarations { args, filters } => {
                run_declarations_command(args, filters.into()).await
            }
        },
    }
}

async fn run_crawl_command(
    crawler_type: CrawlerType,
    args: CrawlArgs,
    filters: Option<CrawlerFilters>,
) -> Result<(), Box<dyn Error>> {
    let mut config = config_store::load()?;
    apply_args_to_config(&mut config, args)?;
    config.validate()?;
    if let Some(filters) = filters {
        filters.validate()?;
    }

    let download_path = if crawler_type == CrawlerType::ValidateCredentials {
        None
    } else {
        Some(prepare_download_directory(&config)?)
    };
    let mut crawler = Crawler::new(crawler_type, config).with_observer(CliCrawlObserver);
    if let Some(filters) = filters {
        crawler = crawler.with_filters(filters);
    }
    if let Some(download_path) = download_path {
        crawler = crawler.with_event_handler(handlers::invoice_handler(download_path));
    }

    let response = crawler.run().await?;
    println!("{}", serde_json::to_string(&response)?);
    Ok(())
}

async fn run_invoice_lookup_command(
    args: CrawlArgs,
    lookups: Vec<InvoiceLookup>,
) -> Result<(), Box<dyn Error>> {
    let mut config = config_store::load()?;
    apply_args_to_config(&mut config, args)?;
    config.validate()?;
    let download_path = prepare_download_directory(&config)?;
    let crawler = Crawler::new(CrawlerType::DownloadInvoicesByUuid, config)
        .with_observer(CliCrawlObserver)
        .with_lookups(lookups)
        .with_event_handler(handlers::invoice_handler(download_path));
    let response = crawler.run().await?;
    println!("{}", serde_json::to_string(&response)?);
    Ok(())
}

async fn run_declarations_command(
    args: CrawlArgs,
    filters: DeclarationFilters,
) -> Result<(), Box<dyn Error>> {
    let mut config = config_store::load()?;
    apply_args_to_config(&mut config, args)?;
    config.validate()?;
    filters.validate()?;
    let download_path = prepare_download_directory(&config)?.join("declarations");
    let crawler = Crawler::new(CrawlerType::DownloadDeclarations, config)
        .with_observer(CliCrawlObserver)
        .with_declaration_filters(filters)
        .with_declaration_event_handler(handlers::declaration_handler(download_path));
    let response = crawler.run().await?;
    println!("{}", serde_json::to_string(&response)?);
    Ok(())
}

async fn run_csf_command(args: CrawlArgs) -> Result<(), Box<dyn Error>> {
    let mut config = config_store::load()?;
    apply_args_to_config(&mut config, args)?;
    config.validate()?;
    let download_path = prepare_download_directory(&config)?;
    let crawler = Crawler::new(CrawlerType::DownloadCsf, config)
        .with_observer(CliCrawlObserver)
        .with_csf_event_handler(handlers::csf_handler(download_path));
    let response = crawler.run().await?;
    println!("{}", serde_json::to_string(&response)?);
    Ok(())
}

fn apply_args_to_config(config: &mut CrawlerConfig, args: CrawlArgs) -> Result<(), Box<dyn Error>> {
    if let Some(username) = args.username {
        config.credentials.username = username;
    }
    if let Some(password) = args.password {
        config.credentials.password = password;
    }
    if let Some(path) = args.crt {
        config.credentials.certificate = Some(resolve_path(&path)?.into());
    }
    if let Some(path) = args.key {
        config.credentials.private_key = Some(resolve_path(&path)?.into());
    }
    if let Some(login_type) = args.login_type {
        config.credentials.login_type = login_type;
    }
    if args.head {
        config.options.headless = false;
    }
    if args.no_sandbox {
        config.options.sandbox = false;
    }
    Ok(())
}

fn prepare_download_directory(config: &CrawlerConfig) -> Result<PathBuf, Box<dyn Error>> {
    let path = config_store::documents_folder(&config.credentials.username)?;
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

fn run_config() -> Result<(), Box<dyn Error>> {
    println!("sat-cli config\n");
    let login_type = match prompt("Login type [ciec/fiel] (default: ciec): ")?
        .to_ascii_lowercase()
        .as_str()
    {
        "" | "ciec" => LoginType::Ciec,
        "fiel" => LoginType::Fiel,
        value => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid login type '{value}': expected 'ciec' or 'fiel'"),
            )
            .into());
        }
    };
    let username = prompt("RFC (username): ")?;
    let password = rpassword::prompt_password("Password: ")?;
    let credentials = match login_type {
        LoginType::Ciec => Credentials::ciec(&username, password),
        LoginType::Fiel => Credentials::fiel(
            &username,
            password,
            resolve_path(&prompt("Certificate path (.cer): ")?)?,
            resolve_path(&prompt("Private key path (.key): ")?)?,
        ),
    };
    let config = CrawlerConfig::new(credentials, CrawlerOptions::default());
    config.validate()?;
    let path = config_store::save(&config)?;

    println!("\nConfig saved to {}", path.display());
    println!("  username: {username}");
    Ok(())
}

fn run_doctor() -> Result<(), Box<dyn Error>> {
    println!("sat-cli doctor\n");
    match env::var("TWOCAPTCHA_API_KEY") {
        Ok(_) => println!("  [ok] TWOCAPTCHA_API_KEY is set"),
        Err(_) => println!("  [!]  TWOCAPTCHA_API_KEY is not set — captcha solving will fail"),
    }

    let config = config_store::load()?;
    if !config.credentials.username.is_empty() && !config.credentials.password.is_empty() {
        println!(
            "  [ok] Credentials are configured (username: {})",
            config.credentials.username
        );
    } else if !config.credentials.username.is_empty() {
        println!("  [!]  Username is set but password is missing");
    } else {
        println!(
            "  [!]  No credentials found at {}",
            config_store::config_path()?.display()
        );
    }

    if config.credentials.login_type == LoginType::Fiel {
        report_file("Certificate", config.credentials.certificate.as_ref());
        report_file("Private key", config.credentials.private_key.as_ref());
    }

    match env::var_os("SATCLI_DOCUMENTS_FOLDER") {
        Some(path) => println!(
            "  [ok] Custom documents folder: {}",
            PathBuf::from(path).display()
        ),
        None => println!("  [-]  No custom documents folder set — using ~/sat-cli/documents/"),
    }
    Ok(())
}

fn report_file(label: &str, source: Option<&FielSource>) {
    match source {
        Some(FielSource::Path(path)) if path.is_file() => {
            println!("  [ok] {label} file exists: {}", path.display())
        }
        Some(FielSource::Path(path)) => {
            println!("  [!]  {label} file not found: {}", path.display())
        }
        Some(FielSource::Bytes(bytes)) if !bytes.is_empty() => {
            println!("  [ok] {label} provided in memory ({} bytes)", bytes.len())
        }
        Some(FielSource::Bytes(_)) => println!("  [!]  {label} is empty"),
        None => println!(
            "  [!]  FIEL login requires a {}",
            label.to_ascii_lowercase()
        ),
    }
}

fn prompt(label: &str) -> io::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim().to_string())
}

fn resolve_path(value: &str) -> io::Result<PathBuf> {
    let path = if value == "~" {
        dirs::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))?
    } else if let Some(relative) = value.strip_prefix("~/") {
        dirs::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))?
            .join(relative)
    } else {
        PathBuf::from(value)
    };

    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(env::current_dir()?.join(path))
    }
}

fn init_tracing() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("sat_crawler=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .try_init();
}
#[cfg(test)]
mod test_support {
    pub static HOME_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
}
