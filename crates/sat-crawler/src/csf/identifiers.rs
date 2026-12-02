use super::error::CsfError;

/// Kind of taxpayer, derived from the RFC length like SAT does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonKind {
    /// Persona física, 13-character RFC.
    Fisica,
    /// Persona moral, 12-character RFC.
    Moral,
}

/// A syntactically valid, upper-cased RFC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rfc {
    value: String,
    kind: PersonKind,
}

impl Rfc {
    /// Validates the SAT RFC shape: 3 (moral) or 4 (física) letters/`Ñ`/`&`, six digits, and
    /// three alphanumeric characters. Dates and the check digit are not verified.
    pub fn parse(input: &str) -> Result<Self, CsfError> {
        let value = input.trim().to_uppercase();
        let characters: Vec<char> = value.chars().collect();
        let (kind, name_length) = match characters.len() {
            12 => (PersonKind::Moral, 3),
            13 => (PersonKind::Fisica, 4),
            _ => return Err(CsfError::InvalidRfc(input.to_owned())),
        };
        let valid = characters[..name_length]
            .iter()
            .all(|c| c.is_ascii_uppercase() || matches!(c, 'Ñ' | '&'))
            && characters[name_length..name_length + 6]
                .iter()
                .all(char::is_ascii_digit)
            && characters[name_length + 6..]
                .iter()
                .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
        if !valid {
            return Err(CsfError::InvalidRfc(input.to_owned()));
        }
        Ok(Self { value, kind })
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn kind(&self) -> PersonKind {
        self.kind
    }
}

/// Validates an idCIF. It is interpolated into the SAT URL, so only ASCII alphanumerics pass.
pub(crate) fn validate_id_cif(input: &str) -> Result<String, CsfError> {
    let value = input.trim();
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(CsfError::InvalidIdCif(input.to_owned()));
    }
    Ok(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_rfc_by_length_and_normalizes_case() {
        let moral = Rfc::parse(" dim8701081la ").unwrap();
        assert_eq!(moral.as_str(), "DIM8701081LA");
        assert_eq!(moral.kind(), PersonKind::Moral);

        let fisica = Rfc::parse("COSC8001137NA").unwrap();
        assert_eq!(fisica.kind(), PersonKind::Fisica);

        assert_eq!(
            Rfc::parse("ÑAN8701081A1").unwrap().kind(),
            PersonKind::Moral
        );
        assert_eq!(
            Rfc::parse("&AN8701081A1").unwrap().kind(),
            PersonKind::Moral
        );
    }

    #[test]
    fn rejects_malformed_rfc() {
        for input in [
            "bad-rfc",
            "",
            "DIM8701081L",
            "DIM8701081LAAA",
            "DIM87O1081LA",
            "1IM8701081LA",
            "COSC80011-7NA",
        ] {
            assert!(
                matches!(Rfc::parse(input), Err(CsfError::InvalidRfc(_))),
                "{input} must be rejected"
            );
        }
    }

    #[test]
    fn id_cif_must_be_safe_for_the_url() {
        assert_eq!(validate_id_cif(" 1904014102123 ").unwrap(), "1904014102123");
        for input in ["", "12 34", "12_34", "12&D3=1", "../1"] {
            assert!(
                matches!(validate_id_cif(input), Err(CsfError::InvalidIdCif(_))),
                "{input:?} must be rejected"
            );
        }
    }
}
