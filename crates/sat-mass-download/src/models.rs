use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub code: String,
    pub message: String,
}

impl ServiceStatus {
    pub fn is_success(&self) -> bool {
        self.code == "5000"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitResult {
    pub status: ServiceStatus,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum RequestState {
    Accepted = 1,
    InProgress = 2,
    Finished = 3,
    Failed = 4,
    Rejected = 5,
    Expired = 6,
}

impl RequestState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Finished | Self::Failed | Self::Rejected | Self::Expired
        )
    }
}

impl TryFrom<u8> for RequestState {
    type Error = u8;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Accepted),
            2 => Ok(Self::InProgress),
            3 => Ok(Self::Finished),
            4 => Ok(Self::Failed),
            5 => Ok(Self::Rejected),
            6 => Ok(Self::Expired),
            value => Err(value),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyResult {
    pub status: ServiceStatus,
    pub request_state: Option<RequestState>,
    pub request_code: Option<String>,
    pub cfdi_count: Option<u64>,
    pub package_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadResult {
    pub status: ServiceStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<Vec<u8>>,
}
