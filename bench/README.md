# Speed measurement

How many times faster than real time the crate simulates a whole ATmega328P at 16 MHz, with all its
peripherals attached and its outputs taken a simulated millisecond at a time. Two programs, assembled at
start from `programs/`:

- `arduino`: a timer interrupt keeping time, a delay loop on it, an interrupt-driven serial transmitter, one LED;
- `pwm`: all three timers making PWM.

Each runs for 5 simulated seconds, 7 times, in three modes, each in a process of its own: `default` (nothing is asked of the system),
`full speed` (the process asks Windows not to throttle it) and `efficiency` (the process asks to be
throttled, which sends it to the efficiency cores). A line gives the median and all runs, the share of
samples on performance and efficiency cores, and a hash of the chip's state, which must be the same in every
run. Outside Windows nothing is asked and the three modes are the same.

## Running it

On a quiet machine: plugged in, no build or other heavy program running. A number taken under load says
nothing.

    cd bench
    cargo run --release -- --check

It takes about half a minute after the build. With `--check` the exit status is 1 if a budget is missed.

## Budget

Times real time, at least (docs/architecture.md, section 11):

| Program | full speed | efficiency |
|---|---|---|
| `arduino` | 15 | 3 |
| `pwm` | 12 | 3 |

The budget is for the development machine (i9-14900HX).
