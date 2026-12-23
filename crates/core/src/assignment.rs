use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum AssignmentState {
    Proposed,
    Queued,
    Running,
    WaitingForApproval,
    Done,
    Failed,
    Cancelled,
}

impl AssignmentState {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }

    pub fn can_become(self, next: Self) -> bool {
        use AssignmentState::*;

        match self {
            Proposed => matches!(next, Queued | Cancelled),
            Queued => matches!(next, Running | Cancelled),
            Running => matches!(next, WaitingForApproval | Done | Failed | Cancelled),
            WaitingForApproval => matches!(next, Running | Failed | Cancelled),
            Done | Failed | Cancelled => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub id: i64,
    pub parent: Option<i64>,
    pub from_bot: i64,
    pub to_bot: Option<i64>,
    pub brief: String,
    pub state: AssignmentState,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub created: i64,
    pub updated: i64,
    pub result: Option<String>,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct NewAssignment {
    pub parent: Option<i64>,
    pub from_bot: i64,
    pub to_bot: Option<i64>,
    pub brief: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
}
