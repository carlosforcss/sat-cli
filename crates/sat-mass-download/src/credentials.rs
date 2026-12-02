use crate::MassDownloadError;
use openssl::asn1::{Asn1Object, Asn1Time};
use openssl::nid::Nid;
use openssl::pkey::{PKey, Private};
use openssl::x509::X509;
use std::cmp::Ordering;
use std::fmt;
use zeroize::Zeroize;

pub struct Fiel {
    pub(crate) certificate: X509,
    pub(crate) private_key: PKey<Private>,
    rfc: String,
}

impl Fiel {
    pub fn from_der(
        certificate_der: Vec<u8>,
        mut private_key_der: Vec<u8>,
        passphrase: &[u8],
    ) -> Result<Self, MassDownloadError> {
        let certificate =
            X509::from_der(&certificate_der).map_err(MassDownloadError::InvalidCertificate)?;
        let private_key_result =
            PKey::private_key_from_pkcs8_passphrase(&private_key_der, passphrase);
        private_key_der.zeroize();
        let private_key = private_key_result.map_err(MassDownloadError::InvalidPrivateKey)?;

        let public_key = certificate
            .public_key()
            .map_err(MassDownloadError::InvalidCertificate)?;
        if !public_key.public_eq(&private_key) {
            return Err(MassDownloadError::PrivateKeyMismatch);
        }

        let now = Asn1Time::days_from_now(0).map_err(MassDownloadError::InvalidCertificate)?;
        if certificate
            .not_before()
            .compare(&now)
            .map_err(MassDownloadError::InvalidCertificate)?
            == Ordering::Greater
        {
            return Err(MassDownloadError::CertificateNotYetValid);
        }
        if certificate
            .not_after()
            .compare(&now)
            .map_err(MassDownloadError::InvalidCertificate)?
            == Ordering::Less
        {
            return Err(MassDownloadError::CertificateExpired);
        }

        if certificate
            .subject_name()
            .entries_by_nid(Nid::ORGANIZATIONALUNITNAME)
            .next()
            .is_some()
        {
            return Err(MassDownloadError::CsdCertificate);
        }

        let rfc_nid = Asn1Object::from_str("2.5.4.45")
            .map_err(MassDownloadError::InvalidCertificate)?
            .nid();
        let rfc = certificate
            .subject_name()
            .entries()
            .find(|entry| entry.object().nid() == rfc_nid)
            .ok_or(MassDownloadError::MissingRfc)?
            .data()
            .as_utf8()
            .map_err(MassDownloadError::InvalidCertificate)?
            .trim()
            .to_owned();
        if rfc.is_empty() {
            return Err(MassDownloadError::MissingRfc);
        }

        Ok(Self {
            certificate,
            private_key,
            rfc,
        })
    }

    pub fn rfc(&self) -> &str {
        &self.rfc
    }

    pub(crate) fn certificate_der(&self) -> Result<Vec<u8>, MassDownloadError> {
        self.certificate
            .to_der()
            .map_err(|error| MassDownloadError::Signature(error.to_string()))
    }

    pub(crate) fn certificate_serial(&self) -> Result<String, MassDownloadError> {
        self.certificate
            .serial_number()
            .to_bn()
            .and_then(|serial| serial.to_dec_str())
            .map(|serial| serial.to_string())
            .map_err(|error| MassDownloadError::Signature(error.to_string()))
    }

    pub(crate) fn issuer_name(&self) -> Result<String, MassDownloadError> {
        let mut issuer_entries: Vec<_> = self.certificate.issuer_name().entries().collect();
        issuer_entries.reverse();
        let entries: Result<Vec<String>, openssl::error::ErrorStack> = issuer_entries
            .into_iter()
            .map(|entry| {
                let name = entry
                    .object()
                    .nid()
                    .short_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|_| entry.object().to_string());
                let value = entry.data().as_utf8()?.to_string();
                Ok(format!("{name}={}", escape_rfc4514_value(&value)))
            })
            .collect();
        entries
            .map(|entries| entries.join(","))
            .map_err(|error: openssl::error::ErrorStack| {
                MassDownloadError::Signature(error.to_string())
            })
    }
}

fn escape_rfc4514_value(value: &str) -> String {
    let chars: Vec<_> = value.chars().collect();
    let mut escaped = String::with_capacity(value.len());
    for (index, character) in chars.iter().copied().enumerate() {
        if matches!(character, ',' | '+' | '"' | '\\' | '<' | '>' | ';')
            || (index == 0 && matches!(character, ' ' | '#'))
            || (index + 1 == chars.len() && character == ' ')
        {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod issuer_tests {
    use super::escape_rfc4514_value;

    #[test]
    fn escapes_rfc4514_special_characters() {
        assert_eq!(escape_rfc4514_value(" #Test, Inc. "), "\\ #Test\\, Inc.\\ ");
    }
}

impl fmt::Debug for Fiel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Fiel")
            .field("rfc", &self.rfc)
            .field("certificate", &"[PARSED]")
            .field("private_key", &"[REDACTED]")
            .finish()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use openssl::asn1::Asn1Time;
    use openssl::bn::BigNum;
    use openssl::hash::MessageDigest;
    use openssl::rsa::Rsa;
    use openssl::symm::Cipher;
    use openssl::x509::{X509NameBuilder, X509};

    pub(crate) const PASSPHRASE: &[u8] = b"fixture-passphrase";

    pub(crate) fn fixture(with_ou: bool) -> (Vec<u8>, Vec<u8>) {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("C", "MX").unwrap();
        name.append_entry_by_text("O", "SAT Mass Download Test")
            .unwrap();
        if with_ou {
            name.append_entry_by_text("OU", "CSD").unwrap();
        }
        name.append_entry_by_text("2.5.4.45", "AAA010101AAA")
            .unwrap();
        name.append_entry_by_text("CN", "NON PRODUCTION FIXTURE")
            .unwrap();
        let name = name.build();

        let mut serial = BigNum::new().unwrap();
        serial
            .rand(64, openssl::bn::MsbOption::MAYBE_ZERO, false)
            .unwrap();
        let serial = serial.to_asn1_integer().unwrap();
        let mut builder = X509::builder().unwrap();
        builder.set_version(2).unwrap();
        builder.set_serial_number(&serial).unwrap();
        builder.set_subject_name(&name).unwrap();
        builder.set_issuer_name(&name).unwrap();
        builder.set_pubkey(&key).unwrap();
        builder
            .set_not_before(&Asn1Time::from_str_x509("20200101000000Z").unwrap())
            .unwrap();
        builder
            .set_not_after(&Asn1Time::from_str_x509("20991231235959Z").unwrap())
            .unwrap();
        builder.sign(&key, MessageDigest::sha256()).unwrap();
        let certificate = builder.build();

        (
            certificate.to_der().unwrap(),
            key.private_key_to_pkcs8_passphrase(Cipher::aes_256_cbc(), PASSPHRASE)
                .unwrap(),
        )
    }

    #[test]
    fn accepts_matching_fiel_and_extracts_rfc() {
        let (certificate, key) = fixture(false);
        let fiel = Fiel::from_der(certificate, key, PASSPHRASE).unwrap();

        assert_eq!(fiel.rfc(), "AAA010101AAA");
        assert!(!format!("{fiel:?}").contains("fixture-passphrase"));
    }

    #[test]
    fn rejects_csd_certificate_with_organizational_unit() {
        let (certificate, key) = fixture(true);
        let error = Fiel::from_der(certificate, key, PASSPHRASE).unwrap_err();

        assert!(matches!(error, MassDownloadError::CsdCertificate));
    }

    #[test]
    fn rejects_wrong_passphrase() {
        let (certificate, key) = fixture(false);
        let error = Fiel::from_der(certificate, key, b"wrong").unwrap_err();

        assert!(matches!(error, MassDownloadError::InvalidPrivateKey(_)));
    }

    #[test]
    fn rejects_mismatched_private_key() {
        let (certificate, _) = fixture(false);
        let (_, key) = fixture(false);
        let error = Fiel::from_der(certificate, key, PASSPHRASE).unwrap_err();

        assert!(matches!(error, MassDownloadError::PrivateKeyMismatch));
    }
}
