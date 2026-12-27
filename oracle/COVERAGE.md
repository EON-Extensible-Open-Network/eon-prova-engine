<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# What the comparison set covers

Written by `node coverage.mjs` from a run of every sketch in `sketches/` on
avr8js 0.21.1 as published. Do not edit.

## Programs

| Sketch | Chip | Instructions | Cycles | Interrupts entered |
|---|---|---|---|---|
| `analog_print` | atmega328p | 2448402 | 3200000 | 399 |
| `blink` | atmega328p | 1633497 | 3200001 | 291 |
| `button_eeprom` | atmega328p | 2658083 | 4000000 | 315 |
| `cov_adc` | atmega328p | 303907 | 600000 | 12 |
| `cov_eeprom` | atmega328p | 830988 | 1600000 | 10241 |
| `cov_interrupts` | atmega328p | 892212 | 1500001 | 752 |
| `cov_isa` | atmega328p | 889803 | 1500000 | 0 |
| `cov_mega` | atmega2560-cpu | 10682 | 20001 | 3 |
| `cov_registers` | atmega328p | 110241 | 200001 | 0 |
| `cov_spi` | atmega328p | 68429 | 120000 | 21 |
| `cov_timers` | atmega328p | 1891844 | 3600000 | 6707 |
| `cov_twi` | atmega328p | 126134 | 250000 | 10 |
| `cov_usart` | atmega328p | 643760 | 1200000 | 22 |
| `cov_wdt_clkpr` | atmega328p | 953922 | 1800000 | 14 |
| `i2c_registers` | atmega328p | 2259285 | 3000000 | 1569 |
| `melody` | atmega328p | 1831724 | 2400001 | 466 |
| `pulse_counter` | atmega328p | 2325393 | 3200000 | 370 |
| `pwm_fade` | atmega328p | 2464598 | 3200000 | 247 |
| `rotary_encoder` | atmega328p | 1034150 | 1600001 | 700 |
| `sensor_logger` | atmega328p | 2329068 | 3200001 | 690 |
| `serial_console` | atmega328p | 2780170 | 4000001 | 486 |
| `servo_knob` | atmega328p | 2455696 | 3200000 | 251 |
| `softserial_bridge` | atmega328p | 1519624 | 2400000 | 184 |
| `spi_display` | atmega328p | 1212199 | 1600000 | 711 |
| `traffic_light` | atmega328p | 2415350 | 3600000 | 542 |
| `watchdog_sleeper` | atmega328p | 2160392 | 3800001 | 432 |

## Instructions

avr8js decodes 99 forms; 99 of them ran.

Not executed: none.

Executed only by the ATmega2560 program: `EICALL`, `EIJMP`, `ELPM`, `ELPM(REG)`, `ELPM(INC)`.

Words that are no instruction, executed: 1.

| Form | Times |
|---|---|
| `ADC` | 3230823 |
| `ADD` | 1094416 |
| `ADIW` | 32101 |
| `AND` | 258368 |
| `ANDI` | 254030 |
| `ASR` | 1830 |
| `BCLR` | 520916 |
| `BLD` | 4445 |
| `BRBC` | 2270291 |
| `BRBS` | 1256942 |
| `BSET` | 55793 |
| `BST` | 4601 |
| `CALL` | 539479 |
| `CBI` | 17 |
| `COM` | 12017 |
| `CP` | 613636 |
| `CPC` | 1480848 |
| `CPI` | 438357 |
| `CPSE` | 584112 |
| `DEC` | 682756 |
| `EICALL` | 1 |
| `EIJMP` | 1 |
| `ELPM` | 12 |
| `ELPM(INC)` | 12 |
| `ELPM(REG)` | 12 |
| `EOR` | 617940 |
| `FMUL` | 1152 |
| `FMULS` | 1152 |
| `FMULSU` | 1152 |
| `ICALL` | 2272 |
| `IJMP` | 346 |
| `IN` | 923424 |
| `INC` | 2947 |
| `JMP` | 26422 |
| `LAC` | 1 |
| `LAS` | 1 |
| `LAT` | 1 |
| `LDDY` | 66581 |
| `LDDZ` | 335475 |
| `LDI` | 1426293 |
| `LDS` | 3945777 |
| `LDX` | 90293 |
| `LDX(DEC)` | 34 |
| `LDX(INC)` | 2758 |
| `LDY` | 780 |
| `LDY(DEC)` | 1 |
| `LDY(INC)` | 2284 |
| `LDZ` | 84302 |
| `LDZ(DEC)` | 227 |
| `LDZ(INC)` | 7893 |
| `LPM` | 13 |
| `LPM(INC)` | 61679 |
| `LPM(REG)` | 214725 |
| `LSR` | 35568 |
| `MOV` | 1343975 |
| `MOVW` | 1022495 |
| `MUL` | 61681 |
| `MULS` | 1152 |
| `MULSU` | 1152 |
| `NEG` | 580 |
| `NOP` | 181730 |
| `OR` | 314239 |
| `OUT` | 524930 |
| `POP` | 243890 |
| `PUSH` | 246567 |
| `RCALL` | 2474 |
| `RET` | 544162 |
| `RETI` | 25438 |
| `RJMP` | 6273353 |
| `ROR` | 102883 |
| `SBC` | 1746828 |
| `SBCI` | 616747 |
| `SBI` | 129 |
| `SBIC` | 182100 |
| `SBIS` | 321046 |
| `SBIW` | 1193811 |
| `SBR` | 9594 |
| `SBRC` | 285634 |
| `SBRS` | 92783 |
| `SLEEP` | 424740 |
| `SPM` | 1 |
| `SPM(INC)` | 1 |
| `STDY` | 10393 |
| `STDZ` | 10647 |
| `STS` | 193045 |
| `STX` | 20079 |
| `STX(DEC)` | 934 |
| `STX(INC)` | 5535 |
| `STY` | 557 |
| `STY(DEC)` | 1 |
| `STY(INC)` | 2 |
| `STZ` | 12587 |
| `STZ(DEC)` | 35 |
| `STZ(INC)` | 2439 |
| `SUB` | 641124 |
| `SUBI` | 397185 |
| `SWAP` | 512 |
| `WDR` | 3052 |
| `XCH` | 1 |

## Conditional branches

| Flag | BRBS taken | BRBS not taken | BRBC taken | BRBC not taken |
|---|---|---|---|---|
| C | 380669 | 109482 | 5068 | 79530 |
| Z | 541602 | 224173 | 1364567 | 815929 |
| N | 192 | 347 | 1682 | 513 |
| V | 1 | 1 | 1 | 1 |
| S | 152 | 260 | 436 | 1641 |
| H | 1 | 1 | 1 | 1 |
| T | 16 | 43 | 693 | 226 |
| I | 1 | 1 | 1 | 1 |

## Skips

| Form | No skip | Skips one word | Skips two words |
|---|---|---|---|
| CPSE | 81944 | 463290 | 38878 |
| SBRC | 254114 | 31516 | 4 |
| SBRS | 82174 | 10604 | 5 |
| SBIC | 182040 | 57 | 3 |
| SBIS | 302911 | 18132 | 3 |

## Interrupts entered

| Vector | Times |
|---|---|
| INT0 | 180 |
| INT1 | 122 |
| PCINT0 | 111 |
| PCINT1 | 111 |
| PCINT2 | 143 |
| WDT | 26 |
| TIMER2_COMPA | 1321 |
| TIMER2_COMPB | 676 |
| TIMER2_OVF | 500 |
| TIMER1_COMPA | 758 |
| TIMER1_COMPB | 851 |
| TIMER1_OVF | 478 |
| TIMER0_COMPA | 1104 |
| TIMER0_COMPB | 1067 |
| TIMER0_OVF | 3468 |
| SPI_STC | 21 |
| USART_RX | 69 |
| USART_UDRE | 3603 |
| USART_TX | 1 |
| ADC | 12 |
| EE_READY | 10241 |
| TWI | 569 |

Not covered: `TIMER1_CAPT`, `ANALOG_COMP`, `SPM_READY`.

ATmega2560 watchdog interrupt: 3.

| External interrupt, sense | Times |
|---|---|
| INT0 low level | 15 |
| INT0 any edge | 127 |
| INT0 falling edge | 21 |
| INT0 rising edge | 17 |
| INT1 low level | 15 |
| INT1 any edge | 85 |
| INT1 falling edge | 11 |
| INT1 rising edge | 11 |

Not covered: none.

## Registers

Accesses made by instructions of the ATmega328P sketches (not by peripherals).

| Register | Read | Written |
|---|---|---|
| PINB | 5646 | 24 |
| DDRB | 160 | 162 |
| PORTB | 7413 | 7413 |
| PINC | 594 | 27 |
| DDRC | 5 | 7 |
| PORTC | 7 | 8 |
| PIND | 124429 | 67 |
| DDRD | 138 | 140 |
| PORTD | 5180 | 5180 |
| TIFR0 | 303027 | 55 |
| TIFR1 | 68 | 71 |
| TIFR2 | 28 | 55 |
| PCIFR | 5 | 7 |
| EIFR | 6 | 9 |
| EIMSK | 11 | 24 |
| GPIOR0 | 5 | 4 |
| EECR | 200237 | 142 |
| EEDR | 66 | 36 |
| EEARL | 5 | 96 |
| EEARH | 5 | 96 |
| GTCCR | 4 | 5 |
| TCCR0A | 123 | 204 |
| TCCR0B | 62 | 156 |
| TCNT0 | 310263 | 60 |
| OCR0A | 4 | 90 |
| OCR0B | 4 | 131 |
| GPIOR1 | 4 | 3 |
| GPIOR2 | 4 | 3 |
| SPCR | 423 | 126 |
| SPSR | 25795 | 122 |
| SPDR | 1841 | 1842 |
| ACSR | 4 | 3 |
| SMCR | 42 | 43 |
| MCUSR | 10 | 9 |
| MCUCR | 4 | 5 |
| SPMCSR | 4 | 3 |
| SPL | 995 | 1419 |
| SPH | 995 | 1419 |
| SREG | 571323 | 519193 |
| WDTCSR | 8 | 75 |
| CLKPR | 18 | 43 |
| PRR | 4 | 3 |
| OSCCAL | 4 | 3 |
| PCICR | 5 | 10 |
| EICRA | 303 | 13 |
| PCMSK0 | 49 | 50 |
| PCMSK1 | 4 | 5 |
| PCMSK2 | 4 | 7 |
| TIMSK0 | 21 | 79 |
| TIMSK1 | 4 | 137 |
| TIMSK2 | 28 | 86 |
| ADCL | 631 | 3 |
| ADCH | 631 | 3 |
| ADCSRA | 165427 | 717 |
| ADCSRB | 4 | 5 |
| ADMUX | 4 | 629 |
| DIDR0 | 4 | 4 |
| DIDR1 | 4 | 3 |
| TCCR1A | 6840 | 7042 |
| TCCR1B | 38 | 295 |
| TCCR1C | 4 | 67 |
| TCNT1L | 7472 | 123 |
| TCNT1H | 7472 | 123 |
| ICR1L | 4 | 67 |
| ICR1H | 4 | 67 |
| OCR1AL | 4 | 170 |
| OCR1AH | 4 | 170 |
| OCR1BL | 4 | 172 |
| OCR1BH | 4 | 172 |
| TCCR2A | 113 | 219 |
| TCCR2B | 81 | 182 |
| TCNT2 | 3032 | 58 |
| OCR2A | 4 | 112 |
| OCR2B | 4 | 129 |
| ASSR | 4 | 4 |
| TWBR | 4 | 9 |
| TWSR | 662 | 9 |
| TWAR | 5 | 4 |
| TWDR | 185 | 241 |
| TWCR | 224 | 678 |
| TWAMR | 4 | 4 |
| UCSR0A | 47480 | 3898 |
| UCSR0B | 42223 | 3991 |
| UCSR0C | 4 | 64 |
| UBRR0L | 4 | 64 |
| UBRR0H | 4 | 64 |
| UDR0 | 77 | 4868 |

Never read: none.

Never written: none.

## Timers

Numbers are instructions after which the counter had another value than before.

### Timer 0

| Waveform mode | Times |
|---|---|
| 0: normal | 64218 |
| 1: phase correct PWM, TOP 0xFF | 12684 |
| 2: CTC | 36056 |
| 3: fast PWM, TOP 0xFF | 727378 |
| 5: phase correct PWM, TOP OCRnA | 12524 |
| 7: fast PWM, TOP OCRnA | 22576 |

Not covered: none.

| Clock | Times |
|---|---|
| /1 | 113884 |
| /8 | 49259 |
| /64 | 712133 |
| /256 | 88 |
| /1024 | 22 |
| external, falling | 15 |
| external, rising | 35 |

Not covered: none.

### Timer 1

| Waveform mode | Times |
|---|---|
| 0: normal | 233105 |
| 1: phase correct 8 bit | 623214 |
| 2: phase correct 9 bit | 8544 |
| 3: phase correct 10 bit | 7760 |
| 4: CTC, TOP OCR1A | 412136 |
| 5: fast PWM 8 bit | 12672 |
| 6: fast PWM 9 bit | 9080 |
| 7: fast PWM 10 bit | 8120 |
| 8: phase and frequency correct, TOP ICR1 | 10120 |
| 9: phase and frequency correct, TOP OCR1A | 10560 |
| 10: phase correct, TOP ICR1 | 10120 |
| 11: phase correct, TOP OCR1A | 10560 |
| 12: CTC, TOP ICR1 | 9432 |
| 14: fast PWM, TOP ICR1 | 11192 |
| 15: fast PWM, TOP OCR1A | 14624 |

Not covered: none.

| Clock | Times |
|---|---|
| /1 | 161054 |
| /8 | 624914 |
| /64 | 612177 |
| /256 | 88 |
| /1024 | 22 |
| external, falling | 32 |
| external, rising | 556 |

Not covered: none.

### Timer 2

| Waveform mode | Times |
|---|---|
| 0: normal | 15097 |
| 1: phase correct PWM, TOP 0xFF | 687675 |
| 2: CTC | 97374 |
| 3: fast PWM, TOP 0xFF | 15272 |
| 5: phase correct PWM, TOP OCRnA | 12524 |
| 7: fast PWM, TOP OCRnA | 22576 |

Not covered: none.

| Clock | Times |
|---|---|
| /1 | 115746 |
| /8 | 12057 |
| /32 | 36597 |
| /64 | 683808 |
| /128 | 1992 |
| /256 | 54 |
| /1024 | 264 |

Not covered: none.

### Compare outputs

| Output and COM bits | Times |
|---|---|
| OC0A mode 1 | 24901 |
| OC0A mode 2 | 62618 |
| OC0A mode 3 | 23048 |
| OC0B mode 1 | 43211 |
| OC0B mode 2 | 62515 |
| OC0B mode 3 | 23048 |
| OC1A mode 1 | 41724 |
| OC1A mode 2 | 79439 |
| OC1A mode 3 | 39884 |
| OC1B mode 1 | 39884 |
| OC1B mode 2 | 78802 |
| OC1B mode 3 | 39884 |
| OC2A mode 1 | 24882 |
| OC2A mode 2 | 61436 |
| OC2A mode 3 | 23048 |
| OC2B mode 1 | 23048 |
| OC2B mode 2 | 61255 |
| OC2B mode 3 | 23048 |

Not covered: none.

## Serial frames sent

| Format | Times |
|---|---|
| 5N1 | 5 |
| 5N2 | 2 |
| 5E1 | 2 |
| 5E2 | 2 |
| 5O1 | 2 |
| 5O2 | 2 |
| 6N1 | 2 |
| 6N2 | 2 |
| 6E1 | 2 |
| 6E2 | 2 |
| 6O1 | 2 |
| 6O2 | 2 |
| 7N1 | 2 |
| 7N2 | 2 |
| 7E1 | 2 |
| 7E2 | 2 |
| 7O1 | 2 |
| 7O2 | 2 |
| 8N1 | 4787 |
| 8N2 | 2 |
| 8E1 | 2 |
| 8E2 | 2 |
| 8O1 | 2 |
| 8O2 | 2 |
| 9N1 | 2 |
| 9N2 | 2 |
| 9E1 | 2 |
| 9E2 | 2 |
| 9O1 | 2 |
| 9O2 | 2 |

Not covered: none.

## SPI transfers

| Setting | Times |
|---|---|
| mode 0, LSB first, /128 | 1 |
| mode 0, LSB first, /16 | 1 |
| mode 0, LSB first, /2 | 1 |
| mode 0, LSB first, /32 | 1 |
| mode 0, LSB first, /4 | 1 |
| mode 0, LSB first, /64 | 2 |
| mode 0, LSB first, /8 | 1 |
| mode 0, MSB first, /128 | 1 |
| mode 0, MSB first, /16 | 1 |
| mode 0, MSB first, /2 | 8 |
| mode 0, MSB first, /32 | 3 |
| mode 0, MSB first, /4 | 1692 |
| mode 0, MSB first, /64 | 2 |
| mode 0, MSB first, /8 | 22 |
| mode 1, LSB first, /128 | 1 |
| mode 1, LSB first, /16 | 1 |
| mode 1, LSB first, /2 | 1 |
| mode 1, LSB first, /32 | 1 |
| mode 1, LSB first, /4 | 1 |
| mode 1, LSB first, /64 | 2 |
| mode 1, LSB first, /8 | 1 |
| mode 1, MSB first, /128 | 1 |
| mode 1, MSB first, /16 | 1 |
| mode 1, MSB first, /2 | 1 |
| mode 1, MSB first, /32 | 1 |
| mode 1, MSB first, /4 | 1 |
| mode 1, MSB first, /64 | 2 |
| mode 1, MSB first, /8 | 1 |
| mode 2, LSB first, /128 | 1 |
| mode 2, LSB first, /16 | 1 |
| mode 2, LSB first, /2 | 1 |
| mode 2, LSB first, /32 | 1 |
| mode 2, LSB first, /4 | 1 |
| mode 2, LSB first, /64 | 2 |
| mode 2, LSB first, /8 | 1 |
| mode 2, MSB first, /128 | 1 |
| mode 2, MSB first, /16 | 1 |
| mode 2, MSB first, /2 | 1 |
| mode 2, MSB first, /32 | 1 |
| mode 2, MSB first, /4 | 1 |
| mode 2, MSB first, /64 | 2 |
| mode 2, MSB first, /8 | 1 |
| mode 3, LSB first, /128 | 1 |
| mode 3, LSB first, /16 | 1 |
| mode 3, LSB first, /2 | 1 |
| mode 3, LSB first, /32 | 1 |
| mode 3, LSB first, /4 | 1 |
| mode 3, LSB first, /64 | 54 |
| mode 3, LSB first, /8 | 1 |
| mode 3, MSB first, /128 | 1 |
| mode 3, MSB first, /16 | 1 |
| mode 3, MSB first, /2 | 1 |
| mode 3, MSB first, /32 | 1 |
| mode 3, MSB first, /4 | 1 |
| mode 3, MSB first, /64 | 2 |
| mode 3, MSB first, /8 | 1 |

## ADC conversions

| Input | Times |
|---|---|
| ADC0 | 89 |
| ADC1 | 299 |
| ADC2 | 98 |
| ADC3 | 40 |
| ADC4 | 9 |
| ADC5 | 9 |
| ADC6 | 9 |
| ADC7 | 9 |
| temperature | 8 |
| 1.1 V | 8 |
| ground | 8 |

Not covered: none.

| Reference | Times |
|---|---|
| AREF | 62 |
| AVCC | 211 |
| 1.1 V | 321 |

Not covered: none.

## Events in the records

| Event | Times |
|---|---|
| PORT | 6002 |
| TX | 4868 |
| RX_OFFER | 76 |
| RX_DONE | 75 |
| SPI_START | 1837 |
| SPI_DONE | 1837 |
| TWI_START | 139 |
| TWI_CONNECT | 137 |
| TWI_WRITE | 101 |
| TWI_READ | 181 |
| TWI_STOP | 116 |
| ADC_START | 626 |
| ADC_DONE | 628 |
| EE_READ | 63 |
| EE_ERASE | 28 |
| EE_WRITE | 28 |
| WDT_RESET | 6 |

Not covered: none.
