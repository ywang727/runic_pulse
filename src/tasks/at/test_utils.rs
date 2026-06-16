//! Test utilities and internal exports for integration testing.
//!
//! This module is only available when the `test-utils` feature is enabled.
//! It re-exports internal modules that are otherwise private, allowing
//! integration tests in the `tests/` directory to perform "white-box" testing
//! without making the library API messy for regular users.

pub mod config {
    pub use super::super::config::*;
}

pub mod uart_rx {
    pub use super::super::uart_rx::*;
}

pub mod parser {
    pub use super::super::parser::*;
}

pub mod dispatcher {
    pub use super::super::dispatcher::*;
}

pub mod client {
    pub use super::super::client::*;
}
