use crate::args::CfdiStatusArgs;
use sat_cfdi_status::{CfdiStatusClient, CfdiStatusQuery};
use std::error::Error;

/// Prints SAT's answer about one CFDI as JSON. A CFDI SAT does not find is printed too
/// (`"state": "not_found"`), not reported as an error.
pub async fn run(args: CfdiStatusArgs) -> Result<(), Box<dyn Error>> {
    let query = CfdiStatusQuery::new(&args.issuer, &args.receiver, &args.total, &args.uuid)?;
    let status = CfdiStatusClient::new()?.query(&query).await?;
    let json = if args.compact {
        serde_json::to_string(&status)?
    } else {
        serde_json::to_string_pretty(&status)?
    };
    println!("{json}");
    Ok(())
}
