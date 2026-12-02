use chrono::NaiveDate;
use serde::Serialize;
use std::collections::BTreeMap;

/// Fiscal data SAT publishes for an RFC and idCIF pair.
///
/// Text fields hold exactly what SAT shows, whitespace-normalized; a blank or missing value is an
/// empty string. Dates are `None` when SAT omits them or they are not `dd-mm-YYYY`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Taxpayer {
    pub rfc: String,
    pub id_cif: String,
    #[serde(flatten)]
    pub identity: Identity,
    pub fecha_inicio_operaciones: Option<NaiveDate>,
    pub situacion_contribuyente: String,
    pub fecha_ultimo_cambio_situacion: Option<NaiveDate>,
    pub entidad_federativa: String,
    pub municipio_delegacion: String,
    pub colonia: String,
    pub localidad: String,
    pub tipo_vialidad: String,
    pub nombre_vialidad: String,
    pub numero_exterior: String,
    pub numero_interior: String,
    pub codigo_postal: String,
    pub correo_electronico: String,
    pub al: String,
    pub regimenes: Vec<Regimen>,
    /// Labeled values SAT showed that this crate has no field for.
    pub extra_data: BTreeMap<String, String>,
}

/// Fields that differ between personas físicas and morales.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "tipo_persona", rename_all = "snake_case")]
pub enum Identity {
    Fisica {
        curp: String,
        nombre: String,
        apellido_paterno: String,
        apellido_materno: String,
        fecha_nacimiento: Option<NaiveDate>,
    },
    Moral {
        razon_social: String,
        regimen_de_capital: String,
        fecha_constitucion: Option<NaiveDate>,
    },
}

/// One fiscal regime registered for the taxpayer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Regimen {
    pub regimen: String,
    /// SAT `c_RegimenFiscal` code, `None` when the regime text is not in the bundled catalog.
    pub regimen_id: Option<String>,
    pub fecha_alta: Option<NaiveDate>,
}
