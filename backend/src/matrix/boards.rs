//! Shared task boards in Matrix rooms (feature `matrix`; docs/tasks.md
//! "Shared boards"): the board worker and the rooms' helpers are
//! rave-boards' (`rave_boards::worker`, `rave_boards::rooms`; #241), here
//! at their old path for [`super::host`]'s `ChatHost`.

pub use rave_boards::rooms::rooms_changed;
pub use rave_boards::worker::spawn;
