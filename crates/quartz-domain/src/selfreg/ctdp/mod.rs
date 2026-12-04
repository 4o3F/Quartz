//! CTDP 定义、预约和事件驱动状态机。

mod adjudication;
mod definition;
mod error;
mod hierarchy;
mod precedent;
mod replay;
mod reservation;
mod state;

pub use error::{ConfigurationError, Error, EventError, JudgmentError, OperationError};

pub use adjudication::{JudgmentTarget, PendingViolation, SuspectId, SuspicionReason};
pub use definition::{ChainDefinition, MonitorCondition, MonitorSettings, Observability, TaskSpec};
pub use hierarchy::{
    GroupProgress, GroupRequirement, Hierarchy, LevelCoordinate, LevelRequirements,
    RequirementProgress, RequirementStatus, ReservationPositionProgress,
};
pub use precedent::{
    MachineConditionRef, Precedent, PrecedentChoice, PrecedentId, PrecedentRecord,
};
pub use replay::replay;
pub use reservation::{
    ActiveReservation, ReservationDefinition, ReservationPhase, ReservationStage, ReservationState,
    StageSignal,
};
pub use state::{
    ChainPhase, ChainState, Command, DeadlineCommand, DefinitionStatus, Event, Session, State,
    UserAction, UserCommand, apply, apply_mut, decide,
};

#[cfg(test)]
mod tests;
