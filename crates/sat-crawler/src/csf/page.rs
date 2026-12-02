use super::error::CsfError;
use super::identifiers::{PersonKind, Rfc};
use super::models::{Identity, Regimen, Taxpayer};
use super::regimen_catalog::regimen_id;
use chrono::NaiveDate;
use scraper::{ElementRef, Html, Selector};
use std::collections::BTreeMap;

/// Parses the SAT QR validator page (`validadorqr.jsf`) into a [`Taxpayer`].
///
/// SAT renders every datum as a two-cell grid row: a bold label cell and a value cell. Rows are
/// matched by label, not by position, so SAT adding, removing, or reordering rows only affects the
/// affected fields. Labels this crate does not know land in [`Taxpayer::extra_data`].
pub fn parse_page(html: &str, rfc: &Rfc, id_cif: &str) -> Result<Taxpayer, CsfError> {
    let document = Html::parse_document(html);
    if let Some(message) = not_found_message(&document) {
        return Err(CsfError::NotFound(message));
    }

    let rows = labeled_rows(&document);
    let mut fields = Fields::default();
    let mut regimenes: Vec<Regimen> = Vec::new();
    let mut extra_data = BTreeMap::new();
    let mut recognized = false;

    for (label, value) in rows {
        let Some(key) = field_key(&label) else {
            extra_data.entry(label).or_insert(value);
            continue;
        };
        recognized = true;
        match key {
            Key::Regimen => regimenes.push(Regimen {
                regimen_id: regimen_id(&value),
                regimen: value,
                fecha_alta: None,
            }),
            Key::FechaAlta => {
                if let Some(last) = regimenes.last_mut() {
                    if last.fecha_alta.is_none() {
                        last.fecha_alta = parse_date(&value);
                    }
                }
            }
            key if key.belongs_to(rfc.kind()) || key.is_common() => fields.set(key, value),
            _ => {
                extra_data.entry(label).or_insert(value);
            }
        }
    }

    if !recognized {
        return Err(CsfError::UnrecognizedPage);
    }

    let identity = match rfc.kind() {
        PersonKind::Fisica => Identity::Fisica {
            curp: fields.text(Key::Curp),
            nombre: fields.text(Key::Nombre),
            apellido_paterno: fields.text(Key::ApellidoPaterno),
            apellido_materno: fields.text(Key::ApellidoMaterno),
            fecha_nacimiento: fields.date(Key::FechaNacimiento),
        },
        PersonKind::Moral => Identity::Moral {
            razon_social: fields.text(Key::RazonSocial),
            regimen_de_capital: fields.text(Key::RegimenDeCapital),
            fecha_constitucion: fields.date(Key::FechaConstitucion),
        },
    };

    Ok(Taxpayer {
        rfc: rfc.as_str().to_owned(),
        id_cif: id_cif.to_owned(),
        identity,
        fecha_inicio_operaciones: fields.date(Key::FechaInicioOperaciones),
        situacion_contribuyente: fields.text(Key::SituacionContribuyente),
        fecha_ultimo_cambio_situacion: fields.date(Key::FechaUltimoCambioSituacion),
        entidad_federativa: fields.text(Key::EntidadFederativa),
        municipio_delegacion: fields.text(Key::MunicipioDelegacion),
        colonia: fields.text(Key::Colonia),
        localidad: fields.text(Key::Localidad),
        tipo_vialidad: fields.text(Key::TipoVialidad),
        nombre_vialidad: fields.text(Key::NombreVialidad),
        numero_exterior: fields.text(Key::NumeroExterior),
        numero_interior: fields.text(Key::NumeroInterior),
        codigo_postal: fields.text(Key::CodigoPostal),
        correo_electronico: fields.text(Key::CorreoElectronico),
        al: fields.text(Key::Al),
        regimenes,
        extra_data,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Curp,
    Nombre,
    ApellidoPaterno,
    ApellidoMaterno,
    FechaNacimiento,
    RazonSocial,
    RegimenDeCapital,
    FechaConstitucion,
    FechaInicioOperaciones,
    SituacionContribuyente,
    FechaUltimoCambioSituacion,
    EntidadFederativa,
    MunicipioDelegacion,
    Colonia,
    Localidad,
    TipoVialidad,
    NombreVialidad,
    NumeroExterior,
    NumeroInterior,
    CodigoPostal,
    CorreoElectronico,
    Al,
    Regimen,
    FechaAlta,
}

impl Key {
    fn belongs_to(self, kind: PersonKind) -> bool {
        match self {
            Key::Curp
            | Key::Nombre
            | Key::ApellidoPaterno
            | Key::ApellidoMaterno
            | Key::FechaNacimiento => kind == PersonKind::Fisica,
            Key::RazonSocial | Key::RegimenDeCapital | Key::FechaConstitucion => {
                kind == PersonKind::Moral
            }
            _ => false,
        }
    }

    fn is_common(self) -> bool {
        !matches!(
            self,
            Key::Curp
                | Key::Nombre
                | Key::ApellidoPaterno
                | Key::ApellidoMaterno
                | Key::FechaNacimiento
                | Key::RazonSocial
                | Key::RegimenDeCapital
                | Key::FechaConstitucion
        )
    }
}

/// Maps a normalized SAT label (without its trailing colon, lower-cased) to a field.
fn field_key(label: &str) -> Option<Key> {
    let label = label.trim_end_matches(':').trim().to_lowercase();
    Some(match label.as_str() {
        "curp" => Key::Curp,
        "nombre" => Key::Nombre,
        "apellido paterno" => Key::ApellidoPaterno,
        "apellido materno" => Key::ApellidoMaterno,
        "fecha nacimiento" => Key::FechaNacimiento,
        "denominación o razón social" => Key::RazonSocial,
        "régimen de capital" => Key::RegimenDeCapital,
        "fecha de constitución" => Key::FechaConstitucion,
        "fecha de inicio de operaciones" => Key::FechaInicioOperaciones,
        "situación del contribuyente" => Key::SituacionContribuyente,
        "fecha del último cambio de situación" => Key::FechaUltimoCambioSituacion,
        "entidad federativa" => Key::EntidadFederativa,
        "municipio o delegación" => Key::MunicipioDelegacion,
        "colonia" => Key::Colonia,
        "localidad" => Key::Localidad,
        "tipo de vialidad" => Key::TipoVialidad,
        "nombre de la vialidad" => Key::NombreVialidad,
        "número exterior" => Key::NumeroExterior,
        "número interior" => Key::NumeroInterior,
        "cp" => Key::CodigoPostal,
        "correo electrónico" => Key::CorreoElectronico,
        "al" => Key::Al,
        "régimen" => Key::Regimen,
        "fecha de alta" => Key::FechaAlta,
        _ => return None,
    })
}

/// First value wins, like the PHP library: SAT repeats no common label except the regime pair.
#[derive(Default)]
struct Fields(std::collections::HashMap<Key, String>);

impl Fields {
    fn set(&mut self, key: Key, value: String) {
        self.0.entry(key).or_insert(value);
    }

    fn text(&self, key: Key) -> String {
        self.0.get(&key).cloned().unwrap_or_default()
    }

    fn date(&self, key: Key) -> Option<NaiveDate> {
        self.0.get(&key).and_then(|value| parse_date(value))
    }
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%d-%m-%Y").ok()
}

/// SAT answers a miss with a PrimeFaces `ui-messages-info-detail` span and no data grid.
fn not_found_message(document: &Html) -> Option<String> {
    let selector = Selector::parse("span.ui-messages-info-detail").expect("static selector");
    document
        .select(&selector)
        .next()
        .map(|element| normalized_text(element))
}

/// Every data-grid row whose first cell carries a `<span>` label, as `(label, value)`.
fn labeled_rows(document: &Html) -> Vec<(String, String)> {
    let rows = Selector::parse("tbody.ui-datatable-data > tr").expect("static selector");
    let span = Selector::parse("span").expect("static selector");
    document
        .select(&rows)
        .filter_map(|row| {
            let mut cells = row
                .children()
                .filter_map(ElementRef::wrap)
                .filter(|cell| cell.value().name() == "td");
            let label_cell = cells.next()?;
            label_cell.select(&span).next()?;
            let label = normalized_text(label_cell);
            if label.is_empty() {
                return None;
            }
            let value = cells.next().map(normalized_text).unwrap_or_default();
            Some((label, value))
        })
        .collect()
}

fn normalized_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}
