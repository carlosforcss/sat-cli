//! Key figures: the fields of a declaration whose label unambiguously names a figure SAT's forms
//! define (ingresos, deducciones, base gravable, impuesto a cargo, IVA acreditable, cantidad a
//! pagar…). They get a stable `key` and are copied to the `key_figures` of the obligation or
//! declaration; the verbatim fields stay where they are printed.
//!
//! Labels are matched whole, ignoring case, accents and spacing, so a label SAT rewords is never
//! mistaken for another figure. The first field with a label wins (SAT prints some totals twice).

use super::model::{Field, Section};
use crate::pdf::fold_str;

/// What an obligation computes, from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// ISR personas físicas, actividad empresarial y profesional.
    IsrBusiness,
    /// ISR retenciones por salarios.
    IsrSalaries,
    Iva,
    Unknown,
}

pub(super) fn kind_of(name: &str) -> Kind {
    let folded = fold_str(name);
    if folded.contains("retenciones por salarios") {
        Kind::IsrSalaries
    } else if folded.contains("valor agregado") || folded.starts_with("iva") {
        Kind::Iva
    } else if folded.contains("actividad empresarial") {
        Kind::IsrBusiness
    } else {
        Kind::Unknown
    }
}

/// The figures of the `DETALLE DEL PAGO` block, common to every obligation.
pub(super) fn payment_key(label: &str) -> Option<&'static str> {
    Some(match fold_str(label).as_str() {
        "a cargo" => "a_cargo",
        "parte actualizada" => "parte_actualizada",
        "recargos" => "recargos",
        "multa por correccion fiscal" => "multa_correccion_fiscal",
        "total de contribuciones" => "total_contribuciones",
        "subsidio para el empleo" => "subsidio_empleo",
        "total de aplicaciones" => "total_aplicaciones",
        "cantidad a cargo" => "cantidad_a_cargo",
        "cantidad a pagar" => "cantidad_a_pagar",
        "a favor" => "a_favor",
        "cantidad a favor" => "cantidad_a_favor",
        _ => return None,
    })
}

/// The figures of an obligation's determination, by kind (current and legacy labels).
pub(super) fn determination_key(kind: Kind, label: &str) -> Option<&'static str> {
    let folded = fold_str(label);
    let folded = folded.as_str();
    match kind {
        Kind::IsrBusiness => Some(match folded {
            "ingresos del mes" | "ingresos del periodo" => "ingresos_mes",
            "total de ingresos del periodo" | "total de ingresos" => "ingresos_total",
            "total de ingresos acumulables" => "ingresos_acumulables",
            "compras y gastos del periodo" => "compras_y_gastos_periodo",
            "total de compras y gastos" => "compras_y_gastos_total",
            "total de deducciones autorizadas" => "deducciones_total",
            "perdidas fiscales de ejercicios anteriores que se aplican en el periodo"
            | "perdidas fiscales de ejercicios anteriores" => "perdidas_aplicadas",
            "base gravable" | "base gravable del pago provisional" => "base_gravable",
            "impuesto causado" | "isr causado" => "impuesto_causado",
            "impuesto del periodo" => "impuesto_periodo",
            "pagos provisionales efectuados con anterioridad" => "pagos_anteriores",
            "total de isr retenido" | "impuesto retenido" => "retenciones",
            "impuesto a cargo" | "isr a cargo" => "impuesto_a_cargo",
            "impuesto a favor" => "impuesto_a_favor",
            "saldo a favor" => "saldo_a_favor",
            _ => return None,
        }),
        Kind::IsrSalaries => Some(match folded {
            "pagos de sueldos" => "sueldos_pagados",
            "pagos exentos de sueldos" => "sueldos_exentos",
            "isr retenido por sueldos" => "isr_retenido_sueldos",
            "isr retenido por sueldos de acuerdo a los registros del contribuyente" => {
                "isr_retenido_registros"
            }
            "impuesto a cargo" => "impuesto_a_cargo",
            _ => return None,
        }),
        Kind::Iva => Some(match folded {
            "valor de los actos o actividades gravados a la tasa del 16%"
            | "actividades gravadas a la tasa del 16%" => "actos_gravados_16",
            "valor de los actos o actividades por los que no se deba pagar el impuesto (exentos)"
            | "actividades exentas" => "actos_exentos",
            "iva a cargo" | "iva cobrado del periodo a la tasa del 16%" => "iva_causado",
            "total de iva acreditable" | "iva acreditable del periodo" => "iva_acreditable",
            "iva retenido" => "iva_retenido",
            "cantidad a cargo" => "iva_a_cargo",
            "acreditamiento del saldo a favor de periodos anteriores (sin exceder de la cantidad a cargo)" => {
                "saldo_favor_acreditado"
            }
            "impuesto a cargo" => "impuesto_a_cargo",
            "impuesto a favor" => "impuesto_a_favor",
            "saldo a favor" => "saldo_a_favor",
            _ => return None,
        }),
        Kind::Unknown => None,
    }
}

/// Sets `key` on the first field of `fields` (depth first, in print order, details of table rows
/// excluded) that `key_of` names, and returns the keyed fields.
pub(super) fn assign_keys(
    sections: &mut [Section],
    key_of: &dyn Fn(&str) -> Option<&'static str>,
) -> Vec<Field> {
    let mut found = Vec::new();
    assign_in(sections, key_of, &mut found);
    found
}

fn assign_in(
    sections: &mut [Section],
    key_of: &dyn Fn(&str) -> Option<&'static str>,
    found: &mut Vec<Field>,
) {
    for section in sections {
        assign_fields(&mut section.fields, key_of, found);
        assign_in(&mut section.sections, key_of, found);
    }
}

/// Same as [`assign_keys`] for a flat list of fields.
pub(super) fn assign_fields(
    fields: &mut [Field],
    key_of: &dyn Fn(&str) -> Option<&'static str>,
    found: &mut Vec<Field>,
) {
    for field in fields {
        let Some(key) = key_of(&field.label) else {
            continue;
        };
        if found.iter().any(|known| known.key.as_deref() == Some(key)) {
            continue;
        }
        field.key = Some(key.to_owned());
        found.push(field.clone());
    }
}

/// The figures of an annual declaration, by the page heading they are printed under.
pub(super) fn annual_key(section: &str, label: &str) -> Option<&'static str> {
    let section = fold_str(section);
    let label = fold_str(label);
    let label = label.as_str();
    if section.starts_with("actividad empresarial") {
        Some(match label {
            "total de ingresos" => "ingresos_total",
            "ingresos acumulables" => "ingresos_acumulables",
            "total de deducciones autorizadas" => "deducciones_autorizadas",
            "utilidad fiscal" => "utilidad_fiscal",
            "perdida fiscal" => "perdida_fiscal",
            "utilidad gravable" => "utilidad_gravable",
            "ptu pagada en el ejercicio" => "ptu_pagada",
            "perdidas fiscales de ejercicios anteriores, aplicadas en el ejercicio" => {
                "perdidas_aplicadas"
            }
            "pagos provisionales efectuados en el ejercicio" => "pagos_provisionales",
            "isr retenido por personas morales" => "isr_retenido_personas_morales",
            "activo" => "activo",
            "pasivo" => "pasivo",
            "capital" => "capital",
            _ => return None,
        })
    } else if section.starts_with("determinacion del impuesto") {
        Some(match label {
            "ingresos acumulables" => "isr_ingresos_acumulables",
            "deducciones personales" => "isr_deducciones_personales",
            "base gravable" => "isr_base_gravable",
            "isr conforme a la tarifa anual" => "isr_tarifa_anual",
            "pagos provisionales" => "isr_pagos_provisionales",
            "isr retenido" => "isr_retenido",
            "impuesto a cargo del ejercicio" => "impuesto_a_cargo_ejercicio",
            "impuesto a favor del ejercicio" => "impuesto_a_favor_ejercicio",
            _ => return None,
        })
    } else if section.starts_with("determinacion de la nomina") {
        Some(match label {
            "nomina deducible" => "nomina_deducible",
            "sueldos, salarios y asimilados a deducir" => "nomina_a_deducir",
            "sueldos, salarios y asimilados no deducibles" => "nomina_no_deducible",
            _ => return None,
        })
    } else if section.starts_with("subsidio para el empleo") {
        Some(match label {
            "total de subsidio para el empleo disponible" => "subsidio_disponible_total",
            "subsidio disponible para su aplicacion" => "subsidio_disponible",
            _ => return None,
        })
    } else {
        None
    }
}
