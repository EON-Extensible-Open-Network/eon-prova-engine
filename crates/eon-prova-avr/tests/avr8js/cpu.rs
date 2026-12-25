// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `cpu/cpu.spec.ts`. A callback is an `Event::Host` here; the cycle in which it ran is the
//! stamp of its output.

use eon_prova_avr::{Avr, Event, Output, Signal};

use crate::support::outputs;

fn cpu() -> Avr {
    Avr::new(&[0; 1024], 0x1000)
}

/// Every host event that fires in the next `cycles` cycles, with the cycle.
fn events(avr: &mut Avr, cycles: u32) -> Vec<(u32, u64)> {
    let mut fired = Vec::new();
    for _ in 0..cycles {
        avr.cpu.cycles += 1;
        avr.tick();
        fired.extend(outputs(avr).into_iter().map(|output| match output {
            Output {
                at,
                signal: Signal::Host(id),
            } => (id, at),
            other => panic!("unexpected {other:?}"),
        }));
    }
    fired
}

/// should set initial value of SP to the last byte of internal SRAM
#[test]
fn should_set_initial_value_of_sp_to_the_last_byte_of_internal_sram() {
    assert_eq!(cpu().cpu.sp(), 0x10ff);
}

/// should execute queued events after the given number of cycles has passed
#[test]
fn should_execute_queued_events_after_the_given_number_of_cycles_has_passed() {
    let mut avr = cpu();
    for i in [1, 4, 10] {
        avr.cpu.add_event(Event::Host(i), i.into());
    }
    assert_eq!(events(&mut avr, 10), [(1, 1), (4, 4), (10, 10)]);
}

/// should correctly sort the events when added in reverse order
#[test]
fn should_correctly_sort_the_events_when_added_in_reverse_order() {
    let mut avr = cpu();
    for i in [10, 4, 1] {
        avr.cpu.add_event(Event::Host(i), i.into());
    }
    assert_eq!(events(&mut avr, 10), [(1, 1), (4, 4), (10, 10)]);
}

/// should update the number of cycles for the given clock event
#[test]
fn should_update_the_number_of_cycles_for_the_given_clock_event() {
    let mut avr = cpu();
    for i in [1, 4, 10] {
        avr.cpu.add_event(Event::Host(i), i.into());
    }
    avr.cpu.update_event(Event::Host(4), 2);
    avr.cpu.update_event(Event::Host(1), 12);
    assert_eq!(events(&mut avr, 14), [(4, 2), (10, 10), (1, 12)]);
}

/// should remove the given clock event
#[test]
fn should_remove_the_given_clock_event() {
    let mut avr = cpu();
    for i in [1, 4, 10] {
        avr.cpu.add_event(Event::Host(i), i.into());
    }
    avr.cpu.clear_event(Event::Host(4));
    assert_eq!(events(&mut avr, 10), [(1, 1), (10, 10)]);
}

/// should return false if the provided clock event is not scheduled
#[test]
fn should_return_false_if_the_provided_clock_event_is_not_scheduled() {
    let mut avr = cpu();
    for i in [4, 10, 1] {
        avr.cpu.add_event(Event::Host(i), i.into());
    }
    // Both events should be successfully removed
    assert!(avr.cpu.clear_event(Event::Host(4)));
    assert!(avr.cpu.clear_event(Event::Host(10)));
    // And now we should get false, as these events have already been removed
    assert!(!avr.cpu.clear_event(Event::Host(4)));
    assert!(!avr.cpu.clear_event(Event::Host(10)));
}
