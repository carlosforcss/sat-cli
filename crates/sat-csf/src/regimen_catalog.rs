/// `(c_RegimenFiscal id, text SAT prints after the "Régimen de" prefix)`.
///
/// Ported from `phpcfdi/csf-scraper` (MIT).
const CATALOG: &[(&str, &str)] = &[
    ("601", "General de Ley Personas Morales"),
    ("603", "Personas Morales con Fines no Lucrativos"),
    ("605", "Sueldos y Salarios e Ingresos Asimilados a Salarios"),
    ("606", "Arrendamiento"),
    ("607", "Enajenación o Adquisición de Bienes"),
    ("608", "Demás ingresos"),
    (
        "610",
        "Residentes en el Extranjero sin Establecimiento Permanente en México",
    ),
    ("611", "Ingresos por Dividendos (socios y accionistas)"),
    (
        "612",
        "Personas Físicas con Actividades Empresariales y Profesionales",
    ),
    ("614", "Ingresos por intereses"),
    ("615", "ingresos por obtención de premios"),
    ("616", "Sin obligaciones fiscales"),
    (
        "620",
        "Sociedades Cooperativas de Producción que optan por diferir sus ingresos",
    ),
    ("621", "Incorporación Fiscal"),
    (
        "622",
        "Actividades Agrícolas, Ganaderas, Silvícolas y Pesqueras",
    ),
    ("623", "Opcional para Grupos de Sociedades"),
    ("624", "Coordinados"),
    (
        "625",
        "Actividades Empresariales con ingresos a través de Plataformas Tecnológicas",
    ),
    ("626", "Simplificado de Confianza"),
];

/// Returns the catalog id for a regime as SAT prints it, e.g. `Régimen de Incorporación Fiscal`.
pub(crate) fn regimen_id(regimen: &str) -> Option<String> {
    let text = catalog_text(regimen).to_uppercase();
    CATALOG
        .iter()
        .find(|(_, name)| name.to_uppercase() == text)
        .map(|(id, _)| (*id).to_owned())
}

/// Drops the `Régimen [de|de las|de los] ` prefix, a trailing period, and a trailing ` PM`.
fn catalog_text(regimen: &str) -> &str {
    let mut text = regimen.trim();
    for connector in [" de las", " de los", " de", ""] {
        if let Some(rest) = text
            .strip_prefix("Régimen")
            .and_then(|rest| rest.strip_prefix(connector))
            .and_then(|rest| rest.strip_prefix(' '))
        {
            text = rest;
            break;
        }
    }
    let text = text.strip_suffix('.').unwrap_or(text);
    text.strip_suffix(" PM").unwrap_or(text).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_sat_regime_text_to_catalog_ids() {
        for (text, id) in [
            ("Régimen General de Ley Personas Morales", "601"),
            ("Régimen de Incorporación Fiscal", "621"),
            (
                "Régimen de Sueldos y Salarios e Ingresos Asimilados a Salarios",
                "605",
            ),
            ("Régimen Simplificado de Confianza", "626"),
            (
                "Régimen de las Actividades Empresariales con ingresos a través de Plataformas Tecnológicas.",
                "625",
            ),
            (
                "Régimen de las Actividades Agrícolas, Ganaderas, Silvícolas y Pesqueras PM",
                "622",
            ),
        ] {
            assert_eq!(regimen_id(text), Some(id.to_owned()), "{text}");
        }
    }

    #[test]
    fn unknown_regime_has_no_id() {
        assert_eq!(regimen_id("Régimen Inventado"), None);
        assert_eq!(regimen_id(""), None);
    }
}
