use assert_cmd::Command;
use std::path::Path;

fn sat_cli() -> Command {
    Command::cargo_bin("sat-cli").unwrap()
}

/// A one-page PDF (Helvetica 10) drawing each `(y, text)` row, with every value invented.
fn pdf_with_rows(rows: &[(f64, &str)]) -> Vec<u8> {
    let stream: String = rows
        .iter()
        .map(|(y, text)| format!("BT /F1 10 Tf 10 {y} Td ({text}) Tj ET\n"))
        .collect();
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 200]/Contents 4 0 R\
         /Resources<</Font<</F1 5 0 R>>>>>>"
            .to_owned(),
        format!("<</Length {}>>\nstream\n{stream}\nendstream", stream.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    pdf
}

/// A DIOT acuse as the legacy application serves it: a PDF followed by an HTML page.
fn acuse(operation_number: &str) -> Vec<u8> {
    let operation = format!("Numero de operacion: {operation_number}");
    let mut pdf = pdf_with_rows(&[
        (185.0, "ACUSE DE RECIBO"),
        (
            172.0,
            "DECLARACION INFORMATIVA DE OPERACIONES CON TERCEROS (DIOT)",
        ),
        (150.0, "RFC: XAXX010101000"),
        (138.0, "Nombre: JUAN PEREZ LOPEZ"),
        (126.0, "Tipo de declaracion: Normal"),
        (114.0, "Periodo de la declaracion: Febrero"),
        (102.0, "Fecha y hora de presentacion: 31/03/2025 13:50"),
        (90.0, &operation),
    ]);
    pdf.extend(b"\r\n<!DOCTYPE html><html></html>");
    pdf
}

fn write(directory: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn declarations_parse_prints_the_file_and_its_result() {
    let directory = tempfile::tempdir().unwrap();
    let file = write(directory.path(), "acuse.pdf", &acuse("250050999999"));

    let output = sat_cli()
        .args(["declarations", "parse"])
        .arg(&file)
        .arg("--compact")
        .output()
        .unwrap();

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["file"], file.to_str().unwrap());
    assert_eq!(json["result"]["parser_version"], 2);
    assert_eq!(json["result"]["family"], "diot");
    assert_eq!(json["result"]["document"], "acknowledgement");
    assert_eq!(json["result"]["header"]["operation_number"], "250050999999");
    assert_eq!(json["result"]["header"]["filed_at"], "2025-03-31T13:50:00");
    assert!(json.get("error").is_none());
}

#[test]
fn declarations_parse_a_single_file_prints_pretty_json_unless_compact() {
    let directory = tempfile::tempdir().unwrap();
    let file = write(directory.path(), "acuse.pdf", &acuse("250050999999"));

    let output = sat_cli()
        .args(["declarations", "parse"])
        .arg(&file)
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout).unwrap().lines().count() > 1);
}

#[test]
fn declarations_parse_a_directory_reads_sorted_pdfs_and_reports_failures_on_stderr() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "b.pdf", &acuse("250050999998"));
    write(directory.path(), "a.pdf", &acuse("250050999997"));
    write(directory.path(), "broken.pdf", b"this is not a pdf");
    write(directory.path(), "ignored.txt", b"not a pdf either");

    let output = sat_cli()
        .args(["declarations", "parse"])
        .arg(directory.path())
        .output()
        .unwrap();

    assert!(!output.status.success(), "a failed file fails the command");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let operations: Vec<String> = stdout
        .lines()
        .map(|line| {
            let json: serde_json::Value = serde_json::from_str(line).unwrap();
            json["result"]["header"]["operation_number"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(operations, ["250050999997", "250050999998"]);

    let stderr = String::from_utf8(output.stderr).unwrap();
    let failure: serde_json::Value = serde_json::from_str(stderr.lines().next().unwrap()).unwrap();
    assert!(failure["file"].as_str().unwrap().ends_with("broken.pdf"));
    assert!(failure["error"]
        .as_str()
        .unwrap()
        .contains("cannot read the PDF"));
    assert!(failure.get("result").is_none());
}

#[test]
fn declarations_parse_fails_on_a_pdf_without_an_operation_number() {
    let directory = tempfile::tempdir().unwrap();
    let mut pdf = acuse("250050999999");
    let at = pdf
        .windows(10)
        .position(|window| window == b"Numero de ")
        .unwrap();
    pdf[at..at + 10].copy_from_slice(b"Otra cosa ");

    let output = sat_cli()
        .args(["declarations", "parse"])
        .arg(write(directory.path(), "x.pdf", &pdf))
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("no operation number"));
}

#[test]
fn the_xml_parse_command_is_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "bad.xml", b"<a/>");
    let output = sat_cli()
        .arg("parse")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
}
