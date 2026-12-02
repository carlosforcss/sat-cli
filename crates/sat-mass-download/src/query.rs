use crate::MassDownloadError;
use chrono::{Months, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadDirection {
    Issued,
    Received,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    start: NaiveDateTime,
    end: NaiveDateTime,
    direction: DownloadDirection,
}

impl Query {
    pub fn new(
        start: NaiveDateTime,
        end: NaiveDateTime,
        direction: DownloadDirection,
    ) -> Result<Self, MassDownloadError> {
        if start > end {
            return Err(MassDownloadError::InvalidDateRange { start, end });
        }

        let now = Utc::now().naive_utc();
        if end.date() > now.date() {
            return Err(MassDownloadError::FutureEnd { end });
        }

        let earliest_date = now
            .date()
            .checked_sub_months(Months::new(72))
            .expect("subtracting six years from a current date is representable");
        let earliest = earliest_date
            .and_hms_opt(0, 0, 0)
            .expect("midnight is always valid");
        if start < earliest {
            return Err(MassDownloadError::StartTooOld { start, earliest });
        }

        Ok(Self {
            start,
            end,
            direction,
        })
    }

    pub fn start(&self) -> NaiveDateTime {
        self.start
    }

    pub fn end(&self) -> NaiveDateTime {
        self.end
    }

    pub fn direction(&self) -> DownloadDirection {
        self.direction
    }

    pub(crate) fn attributes(&self, rfc: &str) -> Vec<(&'static str, String)> {
        let mut attributes = vec![
            (
                "FechaFinal",
                self.end.format("%Y-%m-%dT%H:%M:%S").to_string(),
            ),
            (
                "FechaInicial",
                self.start.format("%Y-%m-%dT%H:%M:%S").to_string(),
            ),
            ("RfcSolicitante", rfc.to_owned()),
            ("TipoSolicitud", "CFDI".to_owned()),
        ];
        match self.direction {
            DownloadDirection::Issued => {
                attributes.push(("EstadoComprobante", "Todos".to_owned()));
                attributes.push(("RfcEmisor", rfc.to_owned()));
            }
            DownloadDirection::Received => {
                attributes.push(("EstadoComprobante", "Vigente".to_owned()));
                attributes.push(("RfcReceptor", rfc.to_owned()));
            }
        }
        attributes.sort_unstable_by_key(|(name, _)| *name);
        attributes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Timelike};

    #[test]
    fn validates_order_future_and_six_year_limit() {
        let now = Utc::now().naive_utc();
        let start = now - Duration::days(1);
        assert!(Query::new(start, now, DownloadDirection::Issued).is_ok());
        assert!(matches!(
            Query::new(now, start, DownloadDirection::Issued),
            Err(MassDownloadError::InvalidDateRange { .. })
        ));
        assert!(matches!(
            Query::new(now, now + Duration::days(1), DownloadDirection::Issued),
            Err(MassDownloadError::FutureEnd { .. })
        ));
        assert!(Query::new(
            start,
            now.date().and_hms_opt(23, 59, 59).unwrap(),
            DownloadDirection::Issued
        )
        .is_ok());

        let earliest = now
            .date()
            .checked_sub_months(Months::new(72))
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        assert!(Query::new(earliest, now, DownloadDirection::Issued).is_ok());
        assert!(matches!(
            Query::new(
                earliest - Duration::seconds(1),
                now,
                DownloadDirection::Issued
            ),
            Err(MassDownloadError::StartTooOld { .. })
        ));
    }

    #[test]
    fn emits_sorted_direction_specific_attributes() {
        let start = (Utc::now() - Duration::days(1))
            .naive_utc()
            .with_nanosecond(0)
            .unwrap();
        let end = start + Duration::hours(1);
        let issued = Query::new(start, end, DownloadDirection::Issued).unwrap();
        let received = Query::new(start, end, DownloadDirection::Received).unwrap();

        let issued_attributes = issued.attributes("AAA010101AAA");
        let issued_names: Vec<_> = issued_attributes.iter().map(|(name, _)| *name).collect();
        assert!(issued_names.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(issued_attributes.contains(&("RfcEmisor", "AAA010101AAA".to_owned())));
        assert!(issued_attributes.contains(&("EstadoComprobante", "Todos".to_owned())));

        let received_attributes = received.attributes("AAA010101AAA");
        assert!(received_attributes.contains(&("RfcReceptor", "AAA010101AAA".to_owned())));
        assert!(received_attributes.contains(&("EstadoComprobante", "Vigente".to_owned())));
        assert!(!received_attributes
            .iter()
            .any(|(name, _)| *name == "RfcEmisor"));
    }
}
