// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What Windows does with the speed of this process, and on which kind of core it runs.
//!
//! Windows may throttle a process that it thinks nobody waits for to the efficiency cores, where the
//! simulation is several times slower. An application has to ask for full speed for its simulation
//! (`ProcessPowerThrottling`, `EXECUTION_SPEED` off). The engine never does: it is a library without any
//! knowledge of the operating system, and what a process may take is for the program that owns it to say.
//! That is why the calls are here, and why this is the only file with `unsafe` in it.

/// What the process asks of the operating system.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Says nothing: the system decides.
    Default,
    /// Asks for full speed, as an application would.
    Full,
    /// Forced to efficiency mode.
    Efficiency,
}

#[cfg(windows)]
mod system {
    use super::Mode;

    #[repr(C)]
    struct Throttling {
        version: u32,
        control: u32,
        state: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetCurrentProcessorNumber() -> u32;
        fn SetProcessInformation(
            process: isize,
            class: i32,
            info: *const Throttling,
            size: u32,
        ) -> i32;
        fn GetSystemCpuSetInformation(
            info: *mut u8,
            size: u32,
            returned: *mut u32,
            process: isize,
            flags: u32,
        ) -> i32;
    }

    const PROCESS_POWER_THROTTLING: i32 = 4;
    const EXECUTION_SPEED: u32 = 1;

    pub fn ask(mode: Mode) -> Result<(), String> {
        let (control, state) = match mode {
            Mode::Default => (0, 0),
            Mode::Full => (EXECUTION_SPEED, 0),
            Mode::Efficiency => (EXECUTION_SPEED, EXECUTION_SPEED),
        };
        let info = Throttling {
            version: 1,
            control,
            state,
        };
        let size = size_of::<Throttling>() as u32;
        // SAFETY: the structure and its size are the ones that this class expects.
        let done = unsafe {
            SetProcessInformation(GetCurrentProcess(), PROCESS_POWER_THROTTLING, &info, size)
        };
        if done == 0 {
            return Err("Windows refused SetProcessInformation".into());
        }
        Ok(())
    }

    /// For each logical processor of group 0, whether it is of the fastest class of this machine.
    pub fn performance_cores() -> Vec<bool> {
        let mut buffer = vec![0u8; 0x1_0000];
        let mut length = 0;
        // SAFETY: the buffer is as long as it is said to be.
        let done = unsafe {
            GetSystemCpuSetInformation(
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut length,
                GetCurrentProcess(),
                0,
            )
        };
        let mut classes = Vec::new();
        let mut rest = &buffer[..if done == 0 { 0 } else { length as usize }];
        // SYSTEM_CPU_SET_INFORMATION: size at 0, group at 12, processor at 14, efficiency class at 18.
        while rest.len() > 18 {
            if rest[12] == 0 && rest[13] == 0 {
                let processor = usize::from(rest[14]);
                classes.resize(classes.len().max(processor + 1), 0);
                classes[processor] = rest[18];
            }
            let size = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            rest = &rest[size.clamp(1, rest.len())..];
        }
        let best = classes.iter().copied().max().unwrap_or(0);
        classes.into_iter().map(|class| class == best).collect()
    }

    pub fn processor() -> usize {
        // SAFETY: it takes nothing and only tells.
        unsafe { GetCurrentProcessorNumber() as usize }
    }
}

#[cfg(not(windows))]
mod system {
    use super::Mode;

    pub fn ask(_: Mode) -> Result<(), String> {
        Ok(())
    }

    pub fn performance_cores() -> Vec<bool> {
        Vec::new()
    }

    pub fn processor() -> usize {
        0
    }
}

pub use system::{ask, performance_cores, processor};
