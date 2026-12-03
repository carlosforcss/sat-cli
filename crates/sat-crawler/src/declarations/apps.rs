//! Which SAT applications serve each `DeclarationKind`. Adding an application of an
//! existing contract family is one entry here (see `docs/declarations.md` §1b).

use super::json_portal::{ConsultPath, JsonApp};
use super::{annual, legacy, PortalError};
use crate::config::DeclarationFilters;
use crate::constants::{
    ANNUAL_BASE_URL, DIGITAL_PLATFORMS_BASE_URL, INFORMATIVE_BASE_URL, LEGACY_PROVISIONAL_BASE_URL,
    PROVISIONAL_BASE_URL,
};
use crate::events::{DeclarationDocument, DeclarationKind, DeclarationSource};
use reqwest::Url;

pub(crate) const PROVISIONAL: JsonApp = JsonApp {
    source: DeclarationSource::Provisional,
    kind: DeclarationKind::Provisional,
    base_url: PROVISIONAL_BASE_URL,
    consult_path: ConsultPath::Query,
    concepts: false,
    obligations: true,
    payment: true,
    first_year: DeclarationFilters::FIRST_YEAR,
};

pub(crate) const DIGITAL_PLATFORMS: JsonApp = JsonApp {
    source: DeclarationSource::DigitalPlatforms,
    kind: DeclarationKind::DigitalPlatforms,
    base_url: DIGITAL_PLATFORMS_BASE_URL,
    consult_path: ConsultPath::Query,
    concepts: false,
    obligations: true,
    payment: true,
    // `ErrorConsulta` for 2019; the application's year list starts at 2020.
    first_year: 2020,
};

pub(crate) const INFORMATIVE: JsonApp = JsonApp {
    source: DeclarationSource::Informative,
    kind: DeclarationKind::Informative,
    base_url: INFORMATIVE_BASE_URL,
    consult_path: ConsultPath::Segment,
    concepts: true,
    obligations: false,
    payment: false,
    first_year: DeclarationFilters::FIRST_YEAR,
};

/// A SAT application the crawler can query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Application {
    Json(&'static JsonApp),
    Annual,
    LegacyProvisional,
}

/// Applications to query for a kind, in crawl order.
pub(crate) fn applications(kind: DeclarationKind) -> &'static [Application] {
    match kind {
        DeclarationKind::Provisional => &[
            Application::Json(&PROVISIONAL),
            Application::LegacyProvisional,
        ],
        DeclarationKind::DigitalPlatforms => &[Application::Json(&DIGITAL_PLATFORMS)],
        DeclarationKind::Annual => &[Application::Annual],
        DeclarationKind::Informative => &[Application::Json(&INFORMATIVE)],
    }
}

impl Application {
    pub(crate) fn source(self) -> DeclarationSource {
        match self {
            Self::Json(app) => app.source,
            Self::Annual => DeclarationSource::Annual,
            Self::LegacyProvisional => DeclarationSource::LegacyProvisional,
        }
    }

    /// Earliest fiscal year the application accepts; earlier years are skipped.
    pub(crate) fn first_year(self) -> i32 {
        match self {
            Self::Json(app) => app.first_year,
            Self::Annual | Self::LegacyProvisional => DeclarationFilters::FIRST_YEAR,
        }
    }

    /// Page opened to sign in.
    pub(crate) fn entry_url(self) -> String {
        let base = match self {
            Self::Json(app) => app.base_url,
            Self::Annual => ANNUAL_BASE_URL,
            Self::LegacyProvisional => LEGACY_PROVISIONAL_BASE_URL,
        };
        format!("{base}/")
    }

    /// Authenticated page used to check that HTTP session cookies are accepted.
    pub(crate) fn probe_url(self) -> Result<Url, PortalError> {
        let document = DeclarationDocument::Acknowledgement;
        match self {
            Self::Json(app) => app
                .consult_url(document)?
                .ok_or_else(|| PortalError::Unexpected("no consult page".into())),
            Self::Annual => annual::consult_url(document),
            Self::LegacyProvisional => legacy::page_url(document),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisional_kind_spans_the_current_and_legacy_applications() {
        let sources: Vec<_> = applications(DeclarationKind::Provisional)
            .iter()
            .map(|app| app.source())
            .collect();
        assert_eq!(
            sources,
            [
                DeclarationSource::Provisional,
                DeclarationSource::LegacyProvisional
            ]
        );
        assert_eq!(
            Application::Json(&DIGITAL_PLATFORMS).entry_url(),
            "https://ptscpteweb.clouda.sat.gob.mx/PlaTec/"
        );
        assert_eq!(Application::Json(&DIGITAL_PLATFORMS).first_year(), 2020);
    }
}
