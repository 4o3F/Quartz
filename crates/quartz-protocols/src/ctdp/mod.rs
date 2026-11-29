//! CTDP 定义、预约和事件驱动状态机。

mod definition;
mod reservation;
mod state;

pub use definition::{ChainDefinition, Observability, TaskSpec};
pub use reservation::{
    ActiveReservation, ReservationDefinition, ReservationPhase, ReservationStage, ReservationState,
    StageSignal,
};
pub use state::{
    ChainPhase, ChainState, Command, Context, DeadlineCommand, DefinitionStatus, Error, Event,
    EventMetadata, LogicalDay, Session, State, UserAction, UserCommand, apply, decide,
};

#[cfg(test)]
mod tests;
