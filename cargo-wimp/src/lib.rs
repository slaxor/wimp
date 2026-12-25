// SPDX-License-Identifier: GPL-3.0-only
//! cargo-wimp: wimp applications from the command line. `cargo wimp
//! package` builds an application's bundle, the one file a desk installs
//! (docs/apps.md in wimp).

pub mod build;
pub mod bundle;
pub mod manifest;
pub mod release_env;
