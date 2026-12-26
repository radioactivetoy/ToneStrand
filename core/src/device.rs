//! A background thread that owns the pedal session, so the window never waits
//! on USB or Wi-Fi. The window sends commands; the thread answers with events.

mod backup;
mod cmd;
mod coalesce;
mod command_center;
mod exec_backup;
mod exec_controls;
mod exec_ir;
mod exec_irusage;
mod exec_live;
mod exec_preset;
mod follow;
mod link;
mod live;
mod moves;
mod notes;
mod refusal;
mod retention;
mod run;
mod slots;

pub use backup::*;
pub use cmd::*;
pub use coalesce::*;
pub use command_center::*;
pub use exec_backup::write_slot_guarded;
use exec_backup::*;
use exec_controls::*;
use exec_ir::*;
pub use exec_irusage::IrUse;
use exec_irusage::*;
use exec_live::*;
use exec_preset::*;
use follow::*;
pub use link::*;
use live::*;
pub use moves::{swap_commands, NO_SPARE_PLACE};
pub use notes::*;
pub use refusal::*;
pub(crate) use retention::prune_self_test_runs;
pub use retention::{set_backup_retention, tidy_plan, tidy_remove, Retention, SELF_TEST_RUNS_KEPT};
pub(crate) use run::run;
pub use slots::*;
