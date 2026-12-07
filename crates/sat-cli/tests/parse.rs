use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn retention_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../sat-parser/tests/fixtures/retentions")
}

fn sat_cli() -> Command {
    Command::cargo_bin("sat-cli").unwrap()
}

#[test]
fn parse_detects_retention_documents() {
    let output = sat_cli()
        .arg("parse")
        .arg(retention_fixtures().join("v2_dividendos.xml"))
        .arg("--compact")
        .output()
        .unwrap();

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["version"], "2.0");
    assert_eq!(json["key"], "14");
    assert_eq!(json["complements"][0]["name"], "Dividendos");
}

#[test]
fn parse_reads_every_retention_in_a_directory() {
    let output = sat_cli()
        .arg("parse")
        .arg(retention_fixtures())
        .output()
        .unwrap();

    assert!(output.status.success());
    let lines = String::from_utf8(output.stdout).unwrap();
    let versions = lines
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["version"].clone())
        .collect::<Vec<_>>();
    assert_eq!(versions, ["1.0", "2.0", "2.0", "2.0", "2.0"]);
}

#[test]
fn parse_reports_retention_errors_without_falling_back_to_cfdi() {
    let directory = tempfile::tempdir().unwrap();
    let unsupported = directory.path().join("unsupported.xml");
    std::fs::write(
        &unsupported,
        r#"<r:Retenciones xmlns:r="http://www.sat.gob.mx/esquemas/retencionpago/3" Version="3.0"/>"#,
    )
    .unwrap();

    let output = sat_cli().arg("parse").arg(&unsupported).output().unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unsupported CFDI de Retenciones document"));
}
