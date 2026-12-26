// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! docs/architecture.md, section 12: the kernel never learns of a chip or a part. tools/check.sh asks
//! cargo the same about the whole workspace.

#[test]
fn the_kernel_uses_time_and_the_solver_and_nothing_else() {
    let manifest = include_str!("../../Cargo.toml");
    let dependencies: Vec<&str> = manifest
        .lines()
        .skip_while(|line| line.trim() != "[dependencies]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split('=').next())
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.starts_with('#'))
        .collect();
    assert_eq!(dependencies, ["eon-prova-analog", "eon-prova-time"]);
}
