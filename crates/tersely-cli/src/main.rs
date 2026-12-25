// Copyright (c) 2024-present Texxeract.
// SPDX-License-Identifier: Apache-2.0
//! The `tersely` command-line tool; all logic lives in the `tersely_cli` library.

use std::process::ExitCode;

fn main() -> ExitCode {
    tersely_cli::run()
}
