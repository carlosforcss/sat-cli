use crate::CfdiStatusError;

/// The data SAT needs to find a CFDI. Built with [`CfdiStatusQuery::new`], which validates and
/// normalises it (RFCs and UUID upper-cased and trimmed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfdiStatusQuery {
    issuer_rfc: String,
    receiver_rfc: String,
    total: String,
    uuid: String,
}

impl CfdiStatusQuery {
    /// `total` is the CFDI's `Total` as a decimal number (`1160.50`, `0`); SAT compares it by
    /// value. RFCs are 12 or 13 characters (letters, digits, `Ñ`, `&`); the UUID is canonical
    /// `8-4-4-4-12` hexadecimal.
    pub fn new(
        issuer_rfc: &str,
        receiver_rfc: &str,
        total: &str,
        uuid: &str,
    ) -> Result<Self, CfdiStatusError> {
        Ok(Self {
            issuer_rfc: rfc(issuer_rfc, "issuer")?,
            receiver_rfc: rfc(receiver_rfc, "receiver")?,
            total: total_of(total)?,
            uuid: uuid_of(uuid)?,
        })
    }

    pub fn issuer_rfc(&self) -> &str {
        &self.issuer_rfc
    }

    pub fn receiver_rfc(&self) -> &str {
        &self.receiver_rfc
    }

    pub fn total(&self) -> &str {
        &self.total
    }

    pub fn uuid(&self) -> &str {
        &self.uuid
    }

    /// SAT's printed expression (`?re=…&rr=…&tt=…&id=…`), the text of the CFDI's QR code. An
    /// `&` inside an RFC is written `&amp;`, as SAT prints it.
    pub fn printed_expression(&self) -> String {
        format!(
            "?re={}&rr={}&tt={}&id={}",
            self.issuer_rfc.replace('&', "&amp;"),
            self.receiver_rfc.replace('&', "&amp;"),
            self.total,
            self.uuid
        )
    }
}

fn rfc(value: &str, which: &str) -> Result<String, CfdiStatusError> {
    let value = value.trim().to_uppercase();
    let len = value.chars().count();
    let valid = (12..=13).contains(&len)
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == 'Ñ' || c == '&');
    if valid {
        Ok(value)
    } else {
        Err(CfdiStatusError::InvalidQuery(format!(
            "{which} RFC {value:?} is not 12 or 13 letters and digits"
        )))
    }
}

fn total_of(value: &str) -> Result<String, CfdiStatusError> {
    let value = value.trim();
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let valid = !whole.is_empty()
        && whole.len() <= 18
        && fraction.len() <= 6
        && whole.chars().all(|c| c.is_ascii_digit())
        && fraction.chars().all(|c| c.is_ascii_digit())
        && !(value.contains('.') && fraction.is_empty());
    if valid {
        Ok(value.to_owned())
    } else {
        Err(CfdiStatusError::InvalidQuery(format!(
            "total {value:?} is not a non-negative decimal with up to 6 decimals"
        )))
    }
}

fn uuid_of(value: &str) -> Result<String, CfdiStatusError> {
    let value = value.trim().to_uppercase();
    let groups: Vec<&str> = value.split('-').collect();
    let valid = groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|g| g.chars().all(|c| c.is_ascii_hexdigit()));
    if valid {
        Ok(value)
    } else {
        Err(CfdiStatusError::InvalidQuery(format!(
            "UUID {value:?} is not 8-4-4-4-12 hexadecimal digits"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "CEE4BE01-ADFA-4DEB-8421-ADD60F0BEDAC";

    #[test]
    fn builds_sat_printed_expression_from_normalised_data() {
        let query = CfdiStatusQuery::new(
            " pot9207213d6 ",
            "DIM8701081LA",
            "2010.01",
            &UUID.to_lowercase(),
        )
        .unwrap();
        assert_eq!(
            query.printed_expression(),
            format!("?re=POT9207213D6&rr=DIM8701081LA&tt=2010.01&id={UUID}")
        );
    }

    #[test]
    fn writes_an_ampersand_in_an_rfc_as_sat_prints_it() {
        let query = CfdiStatusQuery::new("A&B010101AAA", "XAXX010101000", "0", UUID).unwrap();
        assert!(query
            .printed_expression()
            .starts_with("?re=A&amp;B010101AAA&rr="));
    }

    #[test]
    fn rejects_data_that_cannot_identify_a_cfdi() {
        for (issuer, receiver, total, uuid) in [
            ("SHORT", "DIM8701081LA", "1", UUID),
            ("POT9207213D6", "DIM8701081LA&x=1", "1", UUID),
            ("POT9207213D6", "DIM8701081LA", "-1", UUID),
            ("POT9207213D6", "DIM8701081LA", "1.", UUID),
            ("POT9207213D6", "DIM8701081LA", "1.1234567", UUID),
            ("POT9207213D6", "DIM8701081LA", "1e3", UUID),
            ("POT9207213D6", "DIM8701081LA", "", UUID),
            ("POT9207213D6", "DIM8701081LA", "1", "not-a-uuid"),
            (
                "POT9207213D6",
                "DIM8701081LA",
                "1",
                "CEE4BE01ADFA4DEB8421ADD60F0BEDAC",
            ),
        ] {
            assert!(
                matches!(
                    CfdiStatusQuery::new(issuer, receiver, total, uuid),
                    Err(CfdiStatusError::InvalidQuery(_))
                ),
                "{issuer} {receiver} {total} {uuid}"
            );
        }
    }
}
