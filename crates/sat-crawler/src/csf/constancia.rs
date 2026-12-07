use super::error::CsfError;
use super::identifiers::PersonKind;
use super::layout::{lines_from_pdf, words_in, Glyph, Line, Word};
use super::models::Identity;
use super::pdf::identifiers_from_text;
use super::regimen_catalog::regimen_id;
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::BTreeMap;

/// Everything a Constancia de Situación Fiscal PDF states about the taxpayer.
///
/// Text fields hold exactly what the PDF shows, whitespace-normalized; a blank or missing value is
/// an empty string. Dates are `None` when the PDF has none; a date that is present but unreadable
/// is also `None` and is reported in [`Constancia::warnings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Constancia {
    pub rfc: String,
    pub id_cif: String,
    /// Date of "Lugar y Fecha de Emisión".
    pub issued_at: Option<NaiveDate>,
    /// Place of "Lugar y Fecha de Emisión", e.g. `MUNICIPIO , ENTIDAD`.
    pub issued_place: String,
    #[serde(flatten)]
    pub identity: Identity,
    pub nombre_comercial: String,
    pub fecha_inicio_operaciones: Option<NaiveDate>,
    /// "Estatus en el padrón", e.g. `ACTIVO`, `REACTIVADO`, `SUSPENDIDO`, `CANCELADO`.
    pub estatus_padron: String,
    pub fecha_ultimo_cambio_estado: Option<NaiveDate>,
    pub domicilio: Domicilio,
    pub actividades: Vec<ActividadEconomica>,
    pub regimenes: Vec<RegimenConstancia>,
    pub obligaciones: Vec<Obligacion>,
    /// Labeled values some CSF layouts print that have no field here (contact data, domicile
    /// status), keyed by label without the colon.
    pub extra_data: BTreeMap<String, String>,
    /// Sections or values the parser could not read cleanly. Empty for a well-formed CSF.
    pub warnings: Vec<String>,
}

/// "Datos del domicilio registrado".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Domicilio {
    pub codigo_postal: String,
    pub tipo_vialidad: String,
    pub nombre_vialidad: String,
    pub numero_exterior: String,
    pub numero_interior: String,
    pub colonia: String,
    pub localidad: String,
    /// "Nombre del Municipio o Demarcación Territorial".
    pub municipio: String,
    pub entidad_federativa: String,
    pub entre_calle: String,
    pub y_calle: String,
}

/// One row of "Actividades Económicas".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct ActividadEconomica {
    pub orden: Option<u32>,
    pub descripcion: String,
    pub porcentaje: Option<u8>,
    pub fecha_inicio: Option<NaiveDate>,
    pub fecha_fin: Option<NaiveDate>,
}

/// One row of "Regímenes".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct RegimenConstancia {
    pub regimen: String,
    /// SAT `c_RegimenFiscal` code, `None` when the regime text is not in the bundled catalog.
    pub regimen_id: Option<String>,
    pub fecha_inicio: Option<NaiveDate>,
    pub fecha_fin: Option<NaiveDate>,
}

/// One row of "Obligaciones".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Obligacion {
    pub descripcion: String,
    /// "Descripción Vencimiento": when the obligation is due, as SAT words it.
    pub vencimiento: String,
    pub fecha_inicio: Option<NaiveDate>,
    pub fecha_fin: Option<NaiveDate>,
}

/// Parses a Constancia de Situación Fiscal PDF.
///
/// The text layer is read with its positions, so wrapped cells, rows and tables continued on
/// the next page are rebuilt by column, not by guessing from the reading order. Only a document
/// without a valid `RFC:` or `idCIF:` (not a CSF) is an error; anything else the parser cannot
/// read is reported in [`Constancia::warnings`].
pub fn parse_constancia(pdf: &[u8]) -> Result<Constancia, CsfError> {
    constancia_from_lines(&lines_from_pdf(pdf)?)
}

pub(crate) fn constancia_from_lines(lines: &[Line]) -> Result<Constancia, CsfError> {
    let lines: Vec<&Line> = lines.iter().filter(|line| !is_page_number(line)).collect();
    let text: Vec<String> = lines.iter().map(|line| line.text()).collect();
    let identifiers = identifiers_from_text(&text.join("\n"))?;
    let sections = Sections::split(&lines);
    let mut warnings = Vec::new();

    let (issued_place, issued_at) = read_issuance(&sections.header, &mut warnings);
    let issued_at = issued_at.or_else(|| sealed_on(&text));

    for (section, name) in [
        (
            &sections.identity,
            "Datos de Identificación del Contribuyente",
        ),
        (&sections.domicilio, "Datos del domicilio registrado"),
    ] {
        if section.is_none() {
            warnings.push(format!("section {name:?} not found"));
        }
    }
    let mut values = Values::default();
    read_labeled_values(
        sections.identity.as_deref().unwrap_or_default(),
        &mut values,
    );
    read_labeled_values(
        sections.domicilio.as_deref().unwrap_or_default(),
        &mut values,
    );

    let identity = match identifiers.rfc.kind() {
        PersonKind::Fisica => Identity::Fisica {
            curp: values.text(Field::Curp),
            nombre: values.text(Field::Nombre),
            apellido_paterno: values.text(Field::PrimerApellido),
            apellido_materno: values.text(Field::SegundoApellido),
            // Like the constitution date below, only the QR validator has it.
            fecha_nacimiento: None,
        },
        PersonKind::Moral => Identity::Moral {
            razon_social: values.text(Field::RazonSocial),
            regimen_de_capital: values.text(Field::RegimenCapital),
            fecha_constitucion: None,
        },
    };

    let domicilio = Domicilio {
        codigo_postal: values.text(Field::CodigoPostal),
        tipo_vialidad: values.text(Field::TipoVialidad),
        nombre_vialidad: values.text(Field::NombreVialidad),
        numero_exterior: values.text(Field::NumeroExterior),
        numero_interior: values.text(Field::NumeroInterior),
        colonia: values.text(Field::Colonia),
        localidad: values.text(Field::Localidad),
        municipio: values.text(Field::Municipio),
        entidad_federativa: values.text(Field::EntidadFederativa),
        entre_calle: values.text(Field::EntreCalle),
        y_calle: values.text(Field::YCalle),
    };

    let actividades = read_table(&ACTIVIDADES, sections.actividades.as_deref(), &mut warnings)
        .into_iter()
        .map(|row| ActividadEconomica {
            orden: row.number("Orden", &mut warnings),
            descripcion: row.required_text("Actividad Económica", &mut warnings),
            porcentaje: row.number("Porcentaje", &mut warnings),
            fecha_inicio: row.required_date("Fecha Inicio", &mut warnings),
            fecha_fin: row.optional_date("Fecha Fin", &mut warnings),
        })
        .collect();

    let regimenes = read_table(&REGIMENES, sections.regimenes.as_deref(), &mut warnings)
        .into_iter()
        .map(|row| {
            let regimen = row.required_text("Régimen", &mut warnings);
            RegimenConstancia {
                regimen_id: regimen_id(&regimen),
                regimen,
                fecha_inicio: row.required_date("Fecha Inicio", &mut warnings),
                fecha_fin: row.optional_date("Fecha Fin", &mut warnings),
            }
        })
        .collect();

    let obligaciones = read_table(
        &OBLIGACIONES,
        sections.obligaciones.as_deref(),
        &mut warnings,
    )
    .into_iter()
    .map(|row| Obligacion {
        descripcion: row.required_text("Descripción de la Obligación", &mut warnings),
        vencimiento: row.text("Descripción Vencimiento").to_owned(),
        fecha_inicio: row.required_date("Fecha Inicio", &mut warnings),
        fecha_fin: row.optional_date("Fecha Fin", &mut warnings),
    })
    .collect();

    Ok(Constancia {
        rfc: identifiers.rfc.as_str().to_owned(),
        id_cif: identifiers.id_cif,
        issued_at,
        issued_place,
        identity,
        nombre_comercial: values.text(Field::NombreComercial),
        fecha_inicio_operaciones: values.date(Field::FechaInicioOperaciones, &mut warnings),
        estatus_padron: values.text(Field::Estatus),
        fecha_ultimo_cambio_estado: values.date(Field::FechaUltimoCambio, &mut warnings),
        domicilio,
        actividades,
        regimenes,
        obligaciones,
        extra_data: values.extra,
        warnings,
    })
}

/// `Página 1 de 3`, also as `Página [1] de [3]`.
fn is_page_number(line: &Line) -> bool {
    let text = fold_str(&line.text());
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let number = |token: &str| {
        let digits = token.trim_start_matches('[').trim_end_matches(']');
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
    };
    matches!(tokens.as_slice(), ["pagina", n, "de", m] if number(n) && number(m))
}

// ---------------------------------------------------------------------------------------------
// Sections

#[derive(Default)]
struct Sections<'a> {
    /// Everything before "Datos de Identificación del Contribuyente".
    header: Vec<&'a Line>,
    identity: Option<Vec<&'a Line>>,
    domicilio: Option<Vec<&'a Line>>,
    actividades: Option<Vec<&'a Line>>,
    regimenes: Option<Vec<&'a Line>>,
    obligaciones: Option<Vec<&'a Line>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heading {
    Identity,
    Domicilio,
    Actividades,
    Regimenes,
    Obligaciones,
    /// Privacy notice, original chain and digital seal after the last table.
    Closing,
}

impl<'a> Sections<'a> {
    fn split(lines: &[&'a Line]) -> Self {
        let mut sections = Self::default();
        let mut current: Option<Heading> = None;
        for line in lines {
            if let Some(heading) = heading(line) {
                if heading == Heading::Closing {
                    break;
                }
                current = Some(heading);
                sections.slot(heading).get_or_insert_with(Vec::new);
                continue;
            }
            match current {
                None => sections.header.push(line),
                Some(heading) => sections
                    .slot(heading)
                    .get_or_insert_with(Vec::new)
                    .push(line),
            }
        }
        sections
    }

    fn slot(&mut self, heading: Heading) -> &mut Option<Vec<&'a Line>> {
        match heading {
            Heading::Identity => &mut self.identity,
            Heading::Domicilio => &mut self.domicilio,
            Heading::Actividades => &mut self.actividades,
            Heading::Regimenes => &mut self.regimenes,
            Heading::Obligaciones | Heading::Closing => &mut self.obligaciones,
        }
    }
}

fn heading(line: &Line) -> Option<Heading> {
    let text = fold_str(&line.text());
    let title = text.trim().trim_end_matches(':').trim_end();
    match title {
        "datos de identificacion del contribuyente" => Some(Heading::Identity),
        "datos del domicilio registrado" => Some(Heading::Domicilio),
        "actividades economicas" => Some(Heading::Actividades),
        "regimenes" => Some(Heading::Regimenes),
        "obligaciones" => Some(Heading::Obligaciones),
        _ if title.starts_with("sus datos personales son incorporados")
            || title.starts_with("cadena original sello") =>
        {
            Some(Heading::Closing)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Lugar y Fecha de Emisión

const ISSUANCE_LABEL: &str = "lugar y fecha de emision";

/// The value is printed under the label, possibly wrapped, on the same lines as unrelated text
/// of the left column of the page header; per line, only the run of words that horizontally
/// overlaps the label is taken.
fn read_issuance(header: &[&Line], warnings: &mut Vec<String>) -> (String, Option<NaiveDate>) {
    let label: Vec<char> = ISSUANCE_LABEL.chars().collect();
    let Some((index, x0, x1)) = header.iter().enumerate().find_map(|(index, line)| {
        let start = find(&fold_glyphs(&line.glyphs), &label, 0)?;
        let end = start + label.len() - 1;
        Some((index, line.glyphs[start].x0, line.glyphs[end].x1))
    }) else {
        warnings.push("\"Lugar y Fecha de Emisión\" not found".to_owned());
        return (String::new(), None);
    };
    let label = header[index];
    let mut parts: Vec<String> = Vec::new();
    for line in &header[index + 1..] {
        if line.page != label.page || line.y > label.y + 4.0 * label.size {
            break;
        }
        let words = line.words();
        let cluster = clusters(&words, 1.5 * line.size)
            .into_iter()
            .find(|cluster| cluster.iter().any(|word| word.x1 > x0 && word.x0 < x1));
        if let Some(cluster) = cluster {
            parts.extend(cluster.iter().map(|word| word.text.clone()));
        }
        if split_issuance(&parts.join(" ")).is_some() {
            break;
        }
    }
    let text = parts.join(" ");
    match split_issuance(&text) {
        Some((place, date)) => (place, Some(date)),
        None => {
            warnings.push(format!("cannot read \"Lugar y Fecha de Emisión\" {text:?}"));
            (text, None)
        }
    }
}

/// Words of one line grouped into runs separated by gaps wider than `gap`.
fn clusters(words: &[Word], gap: f64) -> Vec<&[Word]> {
    let mut clusters = Vec::new();
    let mut start = 0;
    for index in 1..=words.len() {
        if index == words.len() || words[index].x0 - words[index - 1].x1 > gap {
            if start < index {
                clusters.push(&words[start..index]);
            }
            start = index;
        }
    }
    clusters
}

/// `MUNICIPIO , ENTIDAD A 06 DE DICIEMBRE DE 2026` into place and date.
fn split_issuance(text: &str) -> Option<(String, NaiveDate)> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let at = tokens.len().checked_sub(6)?;
    if tokens[at] != "A" {
        return None;
    }
    let date = parse_date(&tokens[at + 1..].join(" "))?;
    Some((tokens[..at].join(" "), date))
}

/// Issue date from the original chain, `Cadena Original Sello: ||2026/12/06 17:18:05|RFC|...`.
fn sealed_on(lines: &[String]) -> Option<NaiveDate> {
    let line = lines
        .iter()
        .find(|line| fold_str(line).starts_with("cadena original sello:"))?;
    let (_, chain) = line.split_once("||")?;
    NaiveDate::parse_from_str(chain.get(..10)?, "%Y/%m/%d").ok()
}

// ---------------------------------------------------------------------------------------------
// Labeled values (identification and domicile)

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Rfc,
    Curp,
    Nombre,
    PrimerApellido,
    SegundoApellido,
    RazonSocial,
    RegimenCapital,
    FechaInicioOperaciones,
    Estatus,
    FechaUltimoCambio,
    NombreComercial,
    CodigoPostal,
    TipoVialidad,
    NombreVialidad,
    NumeroExterior,
    NumeroInterior,
    Colonia,
    Localidad,
    Municipio,
    EntidadFederativa,
    EntreCalle,
    YCalle,
    /// A label kept in [`Constancia::extra_data`] under this name.
    Extra(&'static str),
}

const LABELS: &[(Field, &str)] = &[
    (Field::Rfc, "RFC:"),
    (Field::Curp, "CURP:"),
    (Field::Nombre, "Nombre (s):"),
    (Field::PrimerApellido, "Primer Apellido:"),
    (Field::SegundoApellido, "Segundo Apellido:"),
    (Field::RazonSocial, "Denominación/Razón Social:"),
    (Field::RegimenCapital, "Régimen Capital:"),
    (
        Field::FechaInicioOperaciones,
        "Fecha inicio de operaciones:",
    ),
    (Field::Estatus, "Estatus en el padrón:"),
    (
        Field::FechaUltimoCambio,
        "Fecha de último cambio de estado:",
    ),
    (Field::NombreComercial, "Nombre Comercial:"),
    (Field::CodigoPostal, "Código Postal:"),
    (Field::TipoVialidad, "Tipo de Vialidad:"),
    (Field::NombreVialidad, "Nombre de Vialidad:"),
    (Field::NumeroExterior, "Número Exterior:"),
    (Field::NumeroInterior, "Número Interior:"),
    (Field::Colonia, "Nombre de la Colonia:"),
    (Field::Localidad, "Nombre de la Localidad:"),
    (
        Field::Municipio,
        "Nombre del Municipio o Demarcación Territorial:",
    ),
    (Field::EntidadFederativa, "Nombre de la Entidad Federativa:"),
    (Field::EntreCalle, "Entre Calle:"),
    (Field::YCalle, "Y Calle:"),
    (Field::Extra("Correo Electrónico"), "Correo Electrónico:"),
    (Field::Extra("Tel. Fijo Lada"), "Tel. Fijo Lada:"),
    (Field::Extra("Tel. Móvil Lada"), "Tel. Móvil Lada:"),
    (Field::Extra("Número"), "Número:"),
    (
        Field::Extra("Estado del domicilio"),
        "Estado del domicilio:",
    ),
    (
        Field::Extra("Estado del contribuyente en el domicilio"),
        "Estado del contribuyente en el domicilio:",
    ),
];

#[derive(Default)]
struct Values {
    fields: BTreeMap<Field, String>,
    extra: BTreeMap<String, String>,
}

impl Values {
    fn append(&mut self, field: Field, text: &str) {
        let slot = match field {
            Field::Extra(name) => self.extra.entry(name.to_owned()).or_default(),
            field => self.fields.entry(field).or_default(),
        };
        for word in text.split_whitespace() {
            if !slot.is_empty() {
                slot.push(' ');
            }
            slot.push_str(word);
        }
    }

    fn text(&self, field: Field) -> String {
        self.fields.get(&field).cloned().unwrap_or_default()
    }

    fn date(&self, field: Field, warnings: &mut Vec<String>) -> Option<NaiveDate> {
        let text = self.fields.get(&field)?;
        if text.is_empty() {
            return None;
        }
        let date = parse_date(text);
        if date.is_none() {
            let label = LABELS
                .iter()
                .find(|(candidate, _)| *candidate == field)
                .map_or("", |(_, label)| label);
            warnings.push(format!("cannot read {label:?} {text:?}"));
        }
        date
    }
}

/// Labels whose left edges are closer than this, in points, form one column.
const LABEL_COLUMN: f64 = 5.0;

/// Reads `Label: value` pairs, one or two columns of them per line.
///
/// The columns are where labels start. A word goes to the label before it in its column, on the
/// same line or, for wrapped values, on an earlier one; so a value that wraps in the right
/// column is not mistaken for part of the next left-column value.
fn read_labeled_values(lines: &[&Line], values: &mut Values) {
    let labels: Vec<Vec<(usize, usize, Field)>> = lines
        .iter()
        .map(|line| find_labels(&fold_glyphs(&line.glyphs)))
        .collect();
    let mut columns: Vec<f64> = lines
        .iter()
        .zip(&labels)
        .flat_map(|(line, found)| found.iter().map(|(start, _, _)| line.glyphs[*start].x0))
        .collect();
    columns.sort_by(f64::total_cmp);
    columns.dedup_by(|later, kept| *later - *kept < LABEL_COLUMN);
    let column_of = |x: f64| {
        columns
            .iter()
            .rposition(|start| *start <= x + LABEL_COLUMN)
            .unwrap_or(0)
    };

    let mut current: Vec<Option<Field>> = vec![None; columns.len()];
    for (line, found) in lines.iter().zip(&labels) {
        let mut cursor = 0;
        let mut append_words = |glyphs: &[Glyph], current: &[Option<Field>]| {
            for word in words_in(glyphs) {
                if let Some(field) = current.get(column_of(word.x0)).copied().flatten() {
                    values.append(field, &word.text);
                }
            }
        };
        for &(start, end, field) in found {
            append_words(&line.glyphs[cursor..start], &current);
            current[column_of(line.glyphs[start].x0)] = Some(field);
            cursor = end;
        }
        append_words(&line.glyphs[cursor..], &current);
    }
}

/// Non-overlapping label occurrences `(start, end, field)` in glyph indices, leftmost first and
/// longest on ties, each starting a word.
fn find_labels(folded: &[char]) -> Vec<(usize, usize, Field)> {
    let mut found: Vec<(usize, usize, Field)> = Vec::new();
    for (field, label) in LABELS {
        let label: Vec<char> = fold_str(label).chars().collect();
        let mut from = 0;
        while let Some(start) = find(folded, &label, from) {
            if start == 0 || !folded[start - 1].is_alphanumeric() {
                found.push((start, start + label.len(), *field));
            }
            from = start + 1;
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut chosen: Vec<(usize, usize, Field)> = Vec::new();
    for candidate in found {
        if chosen.last().is_none_or(|last| candidate.0 >= last.1) {
            chosen.push(candidate);
        }
    }
    chosen
}

// ---------------------------------------------------------------------------------------------
// Tables

struct TableSpec {
    name: &'static str,
    /// Column headers, left to right.
    columns: &'static [&'static str],
}

const ACTIVIDADES: TableSpec = TableSpec {
    name: "Actividades Económicas",
    columns: &[
        "Orden",
        "Actividad Económica",
        "Porcentaje",
        "Fecha Inicio",
        "Fecha Fin",
    ],
};

const REGIMENES: TableSpec = TableSpec {
    name: "Regímenes",
    columns: &["Régimen", "Fecha Inicio", "Fecha Fin"],
};

const OBLIGACIONES: TableSpec = TableSpec {
    name: "Obligaciones",
    columns: &[
        "Descripción de la Obligación",
        "Descripción Vencimiento",
        "Fecha Inicio",
        "Fecha Fin",
    ],
};

/// The column every row fills on its first line; it marks where a row starts.
const ROW_START_COLUMN: &str = "Fecha Inicio";
/// A baseline gap wider than this many font sizes separates rows even without a start date
/// (wrapped lines inside a cell are about 1.15 font sizes apart, rows at least 1.25).
const ROW_GAP: f64 = 1.2;

/// One rebuilt table row: cell texts by column.
struct Row<'s> {
    spec: &'s TableSpec,
    number: usize,
    cells: Vec<String>,
}

impl Row<'_> {
    fn text(&self, column: &str) -> &str {
        let index = self
            .spec
            .columns
            .iter()
            .position(|candidate| *candidate == column)
            .expect("column belongs to the table");
        &self.cells[index]
    }

    fn warn(&self, column: &str, problem: &str, warnings: &mut Vec<String>) {
        warnings.push(format!(
            "{} row {}: {problem} {column:?}",
            self.spec.name, self.number
        ));
    }

    fn cannot_read(&self, column: &str, warnings: &mut Vec<String>) {
        let value = self.text(column);
        warnings.push(format!(
            "{} row {}: cannot read {column:?} {value:?}",
            self.spec.name, self.number
        ));
    }

    fn required_text(&self, column: &str, warnings: &mut Vec<String>) -> String {
        let text = self.text(column);
        if text.is_empty() {
            self.warn(column, "missing", warnings);
        }
        text.to_owned()
    }

    fn number<T: std::str::FromStr>(&self, column: &str, warnings: &mut Vec<String>) -> Option<T> {
        let text = self.text(column);
        if text.is_empty() {
            self.warn(column, "missing", warnings);
            return None;
        }
        let number = text.parse().ok();
        if number.is_none() {
            self.cannot_read(column, warnings);
        }
        number
    }

    fn required_date(&self, column: &str, warnings: &mut Vec<String>) -> Option<NaiveDate> {
        if self.text(column).is_empty() {
            self.warn(column, "missing", warnings);
            return None;
        }
        self.optional_date(column, warnings)
    }

    fn optional_date(&self, column: &str, warnings: &mut Vec<String>) -> Option<NaiveDate> {
        let text = self.text(column);
        if text.is_empty() {
            return None;
        }
        let date = parse_date(text);
        if date.is_none() {
            self.cannot_read(column, warnings);
        }
        date
    }
}

/// Rebuilds a table from the lines between its title and the next section.
///
/// Column boundaries come from the header row: SAT centers each header in its column and the
/// columns are contiguous, so starting from the table's left edge every header center gives
/// the next boundary. Each word goes to the column holding its center. A row starts at a line
/// with a "Fecha Inicio" value; following lines (wrapped cells, also on the next page) extend it.
fn read_table<'s>(
    spec: &'s TableSpec,
    lines: Option<&[&Line]>,
    warnings: &mut Vec<String>,
) -> Vec<Row<'s>> {
    let Some(lines) = lines else {
        return Vec::new();
    };
    let start_column = spec
        .columns
        .iter()
        .position(|column| *column == ROW_START_COLUMN)
        .expect("every CSF table has a start date");
    let headers: Vec<Option<Vec<(f64, f64)>>> = lines
        .iter()
        .map(|line| header_extents(line, spec))
        .collect();
    let Some(left_edge) = lines
        .iter()
        .zip(&headers)
        .filter(|(line, header)| header.is_none() && !is_detached_header(line))
        .filter_map(|(line, _)| line.glyphs.first().map(|glyph| glyph.x0))
        .reduce(f64::min)
    else {
        // A title and header with no rows: an empty table is valid (e.g. no obligations).
        return Vec::new();
    };

    let mut bounds: Option<Vec<f64>> = None;
    let mut rows: Vec<Row> = Vec::new();
    let mut last_line: Option<&Line> = None;
    let mut skipped = 0;
    for (line, header) in lines.iter().zip(&headers) {
        if let Some(header) = header {
            // The layout would be the same if SAT repeated the header on a later page.
            if bounds.is_none() {
                bounds = Some(column_bounds(spec, header, left_edge, warnings));
            }
            continue;
        }
        if is_detached_header(line) {
            continue;
        }
        let Some(bounds) = &bounds else {
            skipped += 1;
            continue;
        };
        let mut cells: Vec<Vec<String>> = vec![Vec::new(); spec.columns.len()];
        for word in line.words() {
            let column = bounds
                .iter()
                .take_while(|bound| word.center() >= **bound)
                .count();
            cells[column].push(word.text);
        }
        let starts_row = match (rows.last(), last_line) {
            (Some(_), Some(previous)) => {
                !cells[start_column].is_empty()
                    || (!cells[0].is_empty()
                        && previous.page == line.page
                        && line.y - previous.y > ROW_GAP * line.size)
            }
            _ => true,
        };
        if starts_row {
            rows.push(Row {
                spec,
                number: rows.len() + 1,
                cells: vec![String::new(); spec.columns.len()],
            });
        }
        let row = rows.last_mut().expect("a row was just ensured");
        for (cell, words) in row.cells.iter_mut().zip(cells) {
            for word in words {
                if !cell.is_empty() {
                    cell.push(' ');
                }
                cell.push_str(&word);
            }
        }
        last_line = Some(line);
    }
    if skipped > 0 {
        warnings.push(format!(
            "{}: header row not found, {skipped} lines skipped",
            spec.name
        ));
    }
    rows
}

/// Horizontal extent of each column header if `line` is the table's header row and holds
/// nothing else. The last header may be missing: older CSFs draw "Fecha Fin" apart.
fn header_extents(line: &Line, spec: &TableSpec) -> Option<Vec<(f64, f64)>> {
    let folded = fold_glyphs(&line.glyphs);
    let mut from = 0;
    let mut matched = 0;
    let mut extents = Vec::with_capacity(spec.columns.len());
    for (index, column) in spec.columns.iter().enumerate() {
        let label: Vec<char> = fold_str(column).chars().collect();
        let Some(start) = find(&folded, &label, from) else {
            if index > 0 && index + 1 == spec.columns.len() {
                break;
            }
            return None;
        };
        from = start + label.len();
        matched += label.iter().filter(|c| **c != ' ').count();
        extents.push((line.glyphs[start].x0, line.glyphs[from - 1].x1));
    }
    let printed = folded.iter().filter(|c| **c != ' ').count();
    (printed == matched).then_some(extents)
}

/// A line holding only "Fecha Fin" headers drawn apart from the header row (older CSFs).
fn is_detached_header(line: &Line) -> bool {
    let folded = fold_str(&line.text());
    let words: Vec<&str> = folded.split_whitespace().collect();
    !words.is_empty() && words.chunks(2).all(|pair| pair == ["fecha", "fin"])
}

/// Boundaries between adjacent columns, in points; `headers` may lack the last column.
/// `left_edge` is where the leftmost cell text starts.
fn column_bounds(
    spec: &TableSpec,
    headers: &[(f64, f64)],
    left_edge: f64,
    warnings: &mut Vec<String>,
) -> Vec<f64> {
    centered_bounds(headers, spec.columns.len() - 1, left_edge).unwrap_or_else(|| {
        warnings.push(format!(
            "{}: column layout not recognized, columns split between headers",
            spec.name
        ));
        headers
            .windows(2)
            .map(|pair| (pair[0].1 + pair[1].0) / 2.0)
            .collect()
    })
}

/// Each header is centered in its column and columns are contiguous, so a column's right
/// border mirrors its left border around the header center. `None` when a border would cut a
/// header, i.e. the headers are not laid out that way.
fn centered_bounds(headers: &[(f64, f64)], boundaries: usize, left_edge: f64) -> Option<Vec<f64>> {
    // Cell text starts about a point right of the cell border.
    let mut border = left_edge - 1.0;
    let mut bounds = Vec::with_capacity(boundaries);
    for (index, &(x0, x1)) in headers.iter().enumerate().take(boundaries) {
        let right = x0 + x1 - border;
        let limit = headers
            .get(index + 1)
            .map_or(f64::INFINITY, |next| next.0 + 2.0);
        if right < x1 - 2.0 || right > limit {
            return None;
        }
        bounds.push(right);
        border = right;
    }
    Some(bounds)
}

// ---------------------------------------------------------------------------------------------
// Text helpers

/// Lowercase without Spanish diacritics, one character per input character so indices match.
fn fold(c: char) -> char {
    match c {
        'á' | 'Á' | 'à' | 'À' | 'ä' | 'Ä' => 'a',
        'é' | 'É' | 'è' | 'È' | 'ë' | 'Ë' => 'e',
        'í' | 'Í' | 'ì' | 'Ì' | 'ï' | 'Ï' => 'i',
        'ó' | 'Ó' | 'ò' | 'Ò' | 'ö' | 'Ö' => 'o',
        'ú' | 'Ú' | 'ù' | 'Ù' | 'ü' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

fn fold_str(text: &str) -> String {
    text.chars().map(fold).collect()
}

fn fold_glyphs(glyphs: &[Glyph]) -> Vec<char> {
    glyphs.iter().map(|glyph| fold(glyph.c)).collect()
}

fn find(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (from..=haystack.len() - needle.len()).find(|&start| haystack[start..].starts_with(needle))
}

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

/// `19/08/2019` or `29 DE JULIO DE 2006`.
fn parse_date(text: &str) -> Option<NaiveDate> {
    let text = text.trim();
    if let Ok(date) = NaiveDate::parse_from_str(text, "%d/%m/%Y") {
        return Some(date);
    }
    let folded = fold_str(text);
    let tokens: Vec<&str> = folded.split_whitespace().collect();
    let [day, "de", month, "de", year] = tokens.as_slice() else {
        return None;
    };
    let month = match *month {
        "setiembre" => 9,
        month => MONTHS.iter().position(|name| *name == month)? + 1,
    };
    NaiveDate::from_ymd_opt(year.parse().ok()?, month as u32, day.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csf::layout::lines_from_fixture;

    const FISICA: &str = include_str!("testdata/constancia_fisica.txt");
    const MORAL: &str = include_str!("testdata/constancia_moral.txt");

    fn parse(fixture: &str) -> Constancia {
        constancia_from_lines(&lines_from_fixture(fixture)).unwrap()
    }

    fn date(text: &str) -> Option<NaiveDate> {
        Some(NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap())
    }

    const MONTHLY: &str =
        "A más tardar el día 17 del mes inmediato posterior al periodo que corresponda.";

    #[test]
    fn persona_fisica_with_one_regime_and_five_obligations() {
        let constancia = parse(FISICA);

        assert_eq!(constancia.warnings, Vec::<String>::new());
        assert_eq!(constancia.rfc, "PELJ800101AB1");
        assert_eq!(constancia.id_cif, "12345678901");
        assert_eq!(
            constancia.issued_place,
            "MUNICIPIO EJEMPLO , ESTADO EJEMPLO"
        );
        assert_eq!(constancia.issued_at, date("2026-12-06"));
        assert_eq!(
            constancia.identity,
            Identity::Fisica {
                curp: "PELJ800101HCHRPN09".to_owned(),
                nombre: "JUAN".to_owned(),
                apellido_paterno: "PEREZ".to_owned(),
                apellido_materno: "LOPEZ".to_owned(),
                fecha_nacimiento: None,
            }
        );
        assert_eq!(constancia.nombre_comercial, "");
        assert_eq!(constancia.fecha_inicio_operaciones, date("2006-07-29"));
        assert_eq!(constancia.estatus_padron, "REACTIVADO");
        assert_eq!(constancia.fecha_ultimo_cambio_estado, date("2016-03-17"));
        assert_eq!(
            constancia.domicilio,
            Domicilio {
                codigo_postal: "31000".to_owned(),
                tipo_vialidad: "CALLE".to_owned(),
                nombre_vialidad: "CALLE UNO".to_owned(),
                numero_exterior: "100".to_owned(),
                numero_interior: String::new(),
                colonia: "CENTRO".to_owned(),
                localidad: "CIUDAD EJEMPLO".to_owned(),
                municipio: "MUNICIPIO EJEMPLO".to_owned(),
                entidad_federativa: "ESTADO EJEMPLO".to_owned(),
                entre_calle: "CALLE DOS".to_owned(),
                y_calle: "CALLE TRES".to_owned(),
            }
        );
        assert_eq!(
            constancia.actividades,
            [ActividadEconomica {
                orden: Some(1),
                descripcion: "Otro autotransporte foráneo de carga general".to_owned(),
                porcentaje: Some(100),
                fecha_inicio: date("2022-10-01"),
                fecha_fin: None,
            }]
        );
        assert_eq!(
            constancia.regimenes,
            [RegimenConstancia {
                regimen:
                    "Régimen de las Personas Físicas con Actividades Empresariales y Profesionales"
                        .to_owned(),
                regimen_id: Some("612".to_owned()),
                fecha_inicio: date("2019-08-19"),
                fecha_fin: None,
            }]
        );
        let obligacion = |descripcion: &str, vencimiento: &str, inicio: &str| Obligacion {
            descripcion: descripcion.to_owned(),
            vencimiento: vencimiento.to_owned(),
            fecha_inicio: date(inicio),
            fecha_fin: None,
        };
        assert_eq!(
            constancia.obligaciones,
            [
                obligacion(
                    "Declaración anual de ISR. Personas Físicas.",
                    "A más tardar el 30 de abril del ejercicio siguiente.",
                    "2019-08-19",
                ),
                obligacion("Pago definitivo mensual de IVA.", MONTHLY, "2019-08-19"),
                obligacion(
                    "Pago provisional mensual de ISR por actividades empresariales. Régimen de Actividades Empresariales y Profesionales",
                    MONTHLY,
                    "2019-08-19",
                ),
                obligacion(
                    "Declaración de proveedores de IVA",
                    "A más tardar el último día del mes inmediato posterior al periodo que corresponda.",
                    "2019-08-19",
                ),
                obligacion(
                    "Entero de retenciones mensuales de ISR por sueldos y salarios",
                    MONTHLY,
                    "2022-10-01",
                ),
            ]
        );
        assert!(constancia.extra_data.is_empty());
    }

    #[test]
    fn persona_moral_with_several_rows_ended_items_and_a_table_over_a_page_break() {
        let constancia = parse(MORAL);

        assert_eq!(constancia.warnings, Vec::<String>::new());
        assert_eq!(constancia.rfc, "EEJ010101AB1");
        assert_eq!(constancia.issued_place, "CIUDAD EJEMPLO , ESTADO EJEMPLO");
        assert_eq!(constancia.issued_at, date("2026-11-03"));
        assert_eq!(
            constancia.identity,
            Identity::Moral {
                razon_social: "EMPRESA EJEMPLO DE SERVICIOS PROFESIONALES Y TECNICOS".to_owned(),
                regimen_de_capital: "SOCIEDAD ANONIMA DE CAPITAL VARIABLE".to_owned(),
                fecha_constitucion: None,
            }
        );
        assert_eq!(constancia.nombre_comercial, "EJEMPLO");
        assert_eq!(constancia.estatus_padron, "ACTIVO");
        assert_eq!(constancia.fecha_inicio_operaciones, date("2001-01-01"));
        assert_eq!(constancia.domicilio.tipo_vialidad, "AVENIDA (AV.)");
        assert_eq!(constancia.domicilio.numero_interior, "PISO 2");
        assert_eq!(
            constancia.domicilio.localidad,
            "OTRA NO ESPECIFICADA EN EL CATALOGO"
        );
        assert_eq!(constancia.domicilio.municipio, "ALVARO OBREGON");
        assert_eq!(constancia.domicilio.entre_calle, "CALLE NORTE");
        assert_eq!(constancia.domicilio.y_calle, "CALLE SUR");
        assert_eq!(
            constancia.extra_data,
            BTreeMap::from([
                (
                    "Correo Electrónico".to_owned(),
                    "contacto@example.com".to_owned()
                ),
                ("Número".to_owned(), "12345678".to_owned()),
                ("Tel. Fijo Lada".to_owned(), "55".to_owned()),
            ])
        );

        let actividades: Vec<_> = constancia
            .actividades
            .iter()
            .map(|a| (a.orden, a.descripcion.as_str(), a.porcentaje, a.fecha_fin))
            .collect();
        assert_eq!(
            actividades,
            [
                (
                    Some(2),
                    "Servicios de consultoría en administración",
                    Some(60),
                    None
                ),
                (
                    Some(1),
                    "Alquiler de oficinas y locales comerciales",
                    Some(30),
                    None
                ),
                (
                    Some(1),
                    "Otros servicios profesionales, científicos y técnicos",
                    Some(10),
                    date("2020-12-31")
                ),
            ]
        );

        let regimenes: Vec<_> = constancia
            .regimenes
            .iter()
            .map(|r| (r.regimen_id.as_deref(), r.fecha_inicio, r.fecha_fin))
            .collect();
        assert_eq!(
            regimenes,
            [
                (Some("601"), date("2001-01-01"), None),
                (Some("626"), date("2022-01-01"), date("2023-12-31")),
                (Some("603"), date("2024-01-01"), None),
            ]
        );

        let obligaciones: Vec<_> = constancia
            .obligaciones
            .iter()
            .map(|o| (o.descripcion.as_str(), o.vencimiento.as_str(), o.fecha_fin))
            .collect();
        assert_eq!(
            obligaciones,
            [
                (
                    "Pago provisional mensual de ISR personas morales régimen general",
                    MONTHLY,
                    None
                ),
                (
                    "Declaración anual de ISR del ejercicio Personas morales.",
                    "Dentro de los tres meses siguientes al cierre del ejercicio.",
                    date("2021-12-31")
                ),
                ("Pago definitivo mensual de IVA.", MONTHLY, None),
                (
                    "Declaración informativa de 50 principales clientes y proveedores de IEPS. TRIMESTRAL",
                    "En los meses de abril, julio, octubre y enero respecto del trimestre anterior",
                    None
                ),
                (
                    "Entero de retenciones mensuales de ISR por sueldos y salarios",
                    MONTHLY,
                    None
                ),
            ]
        );
        assert_eq!(constancia.obligaciones[3].fecha_inicio, date("2014-01-01"));
    }

    #[test]
    fn unreadable_values_become_warnings_not_errors() {
        let fixture = FISICA
            .replace("372:100", "372:1OO")
            .replace(
                "Pago definitivo mensual de IVA. | 266:A más tardar el día 17 del mes inmediato | 449:19/08/2019",
                "Pago definitivo mensual de IVA. | 266:A más tardar el día 17 del mes inmediato | 449:19/18/2019",
            )
            .replace(
                "Declaración de proveedores de IVA | 266:A más tardar el último día del mes inmediato | 449:19/08/2019",
                "Declaración de proveedores de IVA | 266:A más tardar el último día del mes inmediato",
            )
            .replace("238:29 DE JULIO DE 2006", "238:29 DE JULIOS DE 2006");
        let constancia = parse(&fixture);

        assert_eq!(
            constancia.warnings,
            [
                "Actividades Económicas row 1: cannot read \"Porcentaje\" \"1OO\"",
                "Obligaciones row 2: cannot read \"Fecha Inicio\" \"19/18/2019\"",
                "Obligaciones row 4: missing \"Fecha Inicio\"",
                "cannot read \"Fecha inicio de operaciones:\" \"29 DE JULIOS DE 2006\"",
            ]
        );
        assert_eq!(constancia.actividades[0].porcentaje, None);
        assert_eq!(constancia.actividades[0].fecha_inicio, date("2022-10-01"));
        assert_eq!(constancia.obligaciones.len(), 5);
        assert_eq!(constancia.obligaciones[1].fecha_inicio, None);
        assert_eq!(
            constancia.obligaciones[3].descripcion,
            "Declaración de proveedores de IVA"
        );
        assert_eq!(constancia.obligaciones[3].fecha_inicio, None);
        assert_eq!(constancia.fecha_inicio_operaciones, None);
    }

    #[test]
    fn issue_date_falls_back_to_the_original_chain() {
        let fixture = FISICA.replace("1 230.1 10 | 382:Lugar y Fecha de Emisión\n", "");
        let constancia = parse(&fixture);

        assert_eq!(constancia.issued_at, date("2026-12-06"));
        assert_eq!(constancia.issued_place, "");
        assert_eq!(
            constancia.warnings,
            ["\"Lugar y Fecha de Emisión\" not found"]
        );
    }

    #[test]
    fn empty_tables_are_not_warnings() {
        let fixture: String = FISICA
            .lines()
            .filter(|line| !line.starts_with("2 ") || line.contains("Página"))
            .flat_map(|line| [line, "\n"])
            .chain([
                "2 148.6 10 | 241:Actividades Económicas:\n",
                "2 167.5 10 | 47:Orden | 179:Actividad Económica | 377.5:Porcentaje | 439:Fecha Inicio | 516.5:Fecha Fin\n",
                "2 292.0 10 | 268:Obligaciones:\n",
            ])
            .collect();
        let constancia = parse(&fixture);

        assert_eq!(constancia.warnings, Vec::<String>::new());
        assert!(constancia.actividades.is_empty());
        assert!(constancia.regimenes.is_empty());
        assert!(constancia.obligaciones.is_empty());
    }

    #[test]
    fn a_document_without_rfc_or_idcif_is_not_a_csf() {
        let lines = lines_from_fixture("1 100 8 | 40:Factura | 200:Total: 100.00");
        assert!(matches!(
            constancia_from_lines(&lines),
            Err(CsfError::RfcNotInPdf)
        ));
        let without_cif = FISICA.replace("idCIF: 12345678901", "VALIDA");
        assert!(matches!(
            constancia_from_lines(&lines_from_fixture(&without_cif)),
            Err(CsfError::IdCifNotInPdf)
        ));
        assert!(matches!(
            parse_constancia(b"not a pdf"),
            Err(CsfError::Pdf(_))
        ));
    }

    #[test]
    fn serializes_as_stable_snake_case_json() {
        let json = serde_json::to_value(parse(FISICA)).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                "actividades",
                "apellido_materno",
                "apellido_paterno",
                "curp",
                "domicilio",
                "estatus_padron",
                "extra_data",
                "fecha_inicio_operaciones",
                "fecha_nacimiento",
                "fecha_ultimo_cambio_estado",
                "id_cif",
                "issued_at",
                "issued_place",
                "nombre",
                "nombre_comercial",
                "obligaciones",
                "regimenes",
                "rfc",
                "tipo_persona",
                "warnings",
            ]
        );
        assert_eq!(json["tipo_persona"], "fisica");
        assert_eq!(json["issued_at"], "2026-12-06");
        assert_eq!(json["regimenes"][0]["regimen_id"], "612");
        assert_eq!(
            json["obligaciones"][0]["fecha_fin"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn reads_both_date_styles() {
        assert_eq!(parse_date("19/08/2019"), date("2019-08-19"));
        assert_eq!(parse_date("29 DE JULIO DE 2006"), date("2006-07-29"));
        assert_eq!(parse_date("01 de Septiembre de 2020"), date("2020-09-01"));
        assert_eq!(parse_date("31 DE FEBRERO DE 2020"), None);
        assert_eq!(parse_date("2019-08-19"), None);
    }
}
