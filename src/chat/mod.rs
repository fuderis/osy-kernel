//! The CLI side of the chat: session selection, input with slash commands, rendering of
//! the event stream, client-side script execution.

pub mod session;
pub use session::*;

pub mod input;
pub use input::*;

pub mod response;
pub use response::*;

pub mod script;
pub use script::*;
