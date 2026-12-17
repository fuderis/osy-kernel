// Copyright (C) 2026 Bulat Sh. (fuderis) <synapdrake@ya.ru>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <https://www.gnu.org/licenses/>.

//! Osy Kernel: a clean orchestrator (`use_skill`, `run_command`, `web_search`) with the memory,
//! the context and the session state; the work itself is done by skills (agents).

pub mod config;
pub mod error;
pub mod prelude;
pub mod utils;

pub mod chat;
pub mod guard;
pub mod manager;
pub mod memory;
pub mod user;

pub mod commands;
pub mod handlers;
pub mod tools;

pub use manager::Manager;
