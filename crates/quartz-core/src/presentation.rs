//! Tray, notification, annotation, and UI lifecycle decisions for platform adapters.

pub use crate::core::app::annotation::{
    AnnotationChoice, IdleAvailability, IdlePeriod, MIN_ANNOTATION_IDLE_MS,
};
pub use crate::core::app::coordinator::notifications::{
    Content as NotificationContent, Notification, Notifications,
};
pub use crate::core::app::coordinator::tray::{TrayIconState, TrayState, indicator};
pub use crate::tray_mark::render as render_tray_mark;
pub use crate::tray_mark::{TaskbarTheme, TrayBase};
pub use crate::tray_summary::{TraySummary, TrayText};
pub use crate::tray_tooltip::{
    FormatTrayTooltipError, SelfregBadge, SelfregIndicator, TrayTooltip, TrayTooltipText,
};
pub use crate::ui_state::{
    ExitUi, LaunchIntent, PowerSource, RegisterUi, UiControl, UiProcess, UiState,
};
