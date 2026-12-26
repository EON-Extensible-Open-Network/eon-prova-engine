// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Writes and reads random registers of two whole chips made of avr8js 0.21.1, lets time pass, changes pins
// and offers serial bytes, and prints one hash per run over everything that can be seen. main.rs does the
// same with this crate and compares.
//   node record.mjs <oracle folder, after npm ci> <runs> [patched|original] > expected.txt
// `patched`, the default, is avr8js with the corrections of oracle/patches, which this crate has too.
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [folder, runs, variant = 'patched'] = process.argv.slice(2);
const { loadVariant } = await import(pathToFileURL(resolve(folder, 'lib/variant.mjs')));
const { avr8js } = loadVariant(variant);

const STEPS = 2000;
const RAM = 0x100;
const HZ = 16e6;

let seed;
const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) >>> 8;
let hash;
const mix = (byte) => (hash = Math.imul(hash ^ byte, 0x01000193) >>> 0);

// What a step has said. All of it comes in the same cycle, and there only the order of the changes of each
// pin counts: avr8js lets the timers that make a step in one cycle do it in the order of their scheduling.
let changes; // by port: first old value, last value, [pin, level]
let signals;
const signal = (...bytes) => signals.push(bytes.map((byte) => byte & 0xff));
function portSignal(port, value, old) {
  const said = (changes[port] ??= { old, last: old, pins: [] });
  for (let pin = 0; pin < 8; pin++) {
    if (((said.last ^ value) >> pin) & 1) said.pins.push([pin, (value >> pin) & 1]);
  }
  said.last = value;
}
function mixSignals() {
  changes.forEach(({ old, last, pins }, port) => {
    [1, port, old, last, ...pins.sort((a, b) => a[0] - b[0]).flat()].forEach(mix); // the sort is stable
  });
  const difference = (a, b) => a.map((byte, i) => byte - b[i]).find((d) => d !== 0) ?? 0;
  signals.sort(difference).flat().forEach(mix); // those of a kind have the same length
}

const range = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => from + i);
const REGISTERS = {
  atmega328p: [
    ...range(0x23, 0x2b), 0x35, 0x36, 0x37, 0x3b, 0x3c, 0x3d, ...range(0x3f, 0x42), ...range(0x44, 0x48),
    0x4c, 0x4d, 0x4e, 0x54, 0x5d, 0x5e, 0x5f, 0x60, 0x61, 0x68, 0x69, ...range(0x6b, 0x70),
    ...range(0x78, 0x7c), 0x80, 0x81, 0x82, ...range(0x84, 0x8b), ...range(0xb0, 0xb4),
    ...range(0xb8, 0xbc), 0xc0, 0xc1, 0xc2, 0xc4, 0xc5, 0xc6,
  ],
  attiny85: [
    ...range(0x23, 0x27), ...range(0x2d, 0x30), 0x35, 0x36, 0x37, 0x38, ...range(0x3c, 0x3f), 0x41, 0x46,
    ...range(0x48, 0x54), 0x58, 0x59, 0x5a, 0x5b, 0x5d, 0x5e, 0x5f,
  ],
};
// TCCR0B and TCCR1B: avr8js never returns when a timer counts edges that it makes itself.
const NO_CLOCK_PIN = [0x45, 0x81];

function atmega328p(cpu) {
  const clock = new avr8js.AVRClock(cpu, HZ, avr8js.clockConfig);
  const { portBConfig, portCConfig, portDConfig, timer0Config, timer1Config, timer2Config } = avr8js;
  const ports = [portBConfig, portCConfig, portDConfig].map((c) => new avr8js.AVRIOPort(cpu, c));
  for (const config of [timer0Config, timer1Config, timer2Config]) new avr8js.AVRTimer(cpu, config);
  const usart = new avr8js.AVRUSART(cpu, avr8js.usart0Config, HZ);
  usart.onByteTransmit = (byte) => signal(2, byte);
  usart.onRxComplete = () => signal(3, usart.rxByte);
  usart.onConfigurationChange = () => signal(4);
  const spi = new avr8js.AVRSPI(cpu, avr8js.spiConfig, HZ);
  spi.onTransfer = (byte) => {
    signal(5, byte);
    return byte ^ 0x5a;
  };
  const twi = new avr8js.AVRTWI(cpu, avr8js.twiConfig, HZ);
  twi.eventHandler = {
    start: (repeated) => (signal(6, repeated), twi.completeStart()),
    connectToSlave: (address, write) => (signal(7, address, write), twi.completeConnect(address & 1)),
    writeByte: (byte) => (signal(8, byte), twi.completeWrite(byte & 1)),
    readByte: (ack) => (signal(9, ack), twi.completeRead(0xa5)),
    stop: () => (signal(10), twi.completeStop()),
  };
  const adc = new avr8js.AVRADC(cpu, avr8js.adcConfig);
  const eeprom = new avr8js.EEPROMMemoryBackend(1024);
  new avr8js.AVREEPROM(cpu, eeprom, avr8js.eepromConfig);
  new avr8js.AVRWatchdog(cpu, avr8js.watchdogConfig, clock);
  return { clock, ports, usart, adc, eeprom };
}

// avr8js has the parts of an ATtiny85, but not the whole chip.
function attiny85(cpu) {
  const clock = new avr8js.AVRClock(cpu, HZ, { CLKPR: 0x46 });
  const PCINT = { PCIE: 5, PCICR: 0x5b, PCIFR: 0x5a, PCMSK: 0x35, pinChangeInterrupt: 2, mask: 0x3f, offset: 0 };
  const portB = { PIN: 0x36, DDR: 0x37, PORT: 0x38, pinChange: PCINT, externalInterrupts: [] };
  const ports = [new avr8js.AVRIOPort(cpu, portB)];
  new avr8js.AVRTimer(cpu, {
    ...avr8js.timer0Config,
    ovfInterrupt: 5, compAInterrupt: 10, compBInterrupt: 11,
    TIFR: 0x58, TIMSK: 0x59, TCNT: 0x52, TCCRA: 0x4a, TCCRB: 0x53, OCRA: 0x49, OCRB: 0x48,
    TOV: 2, OCFA: 16, OCFB: 8, TOIE: 2, OCIEA: 16, OCIEB: 8,
    compPortA: 0x38, compPinA: 0, compPortB: 0x38, compPinB: 1,
    externalClockPort: 0, externalClockPin: 0,
  });
  new avr8js.ATtinyTimer1(cpu, avr8js.attinyTimer1Config);
  new avr8js.AVRUSI(cpu, ports[0], 0x36, 0, 2);
  const { ADCMuxInputType: T, ADCReference: R } = avr8js;
  const single = (channel) => ({ type: T.SingleEnded, channel });
  const difference = (positiveChannel, negativeChannel, gain) => ({
    type: T.Differential, positiveChannel, negativeChannel, gain,
  });
  const adc = new avr8js.AVRADC(cpu, {
    ADMUX: 0x27, ADCSRA: 0x26, ADCSRB: 0x23, ADCL: 0x24, ADCH: 0x25, DIDR0: 0x34, adcInterrupt: 8,
    numChannels: 4, muxInputMask: 0xf,
    muxChannels: {
      0: single(0), 1: single(1), 2: single(2), 3: single(3),
      4: difference(2, 2, 1), 5: difference(2, 2, 20), 6: difference(2, 3, 1), 7: difference(2, 3, 20),
      8: difference(0, 0, 1), 9: difference(0, 0, 20), 10: difference(0, 1, 1), 11: difference(0, 1, 20),
      12: { type: T.Constant, voltage: 1.1 }, 13: { type: T.Constant, voltage: 0 }, 15: { type: T.Temperature },
    },
    adcReferences: [
      R.AVCC, R.AREF, R.Internal1V1, R.Reserved, R.AVCC, R.AREF, R.Internal2V56, R.Internal2V56,
    ],
  });
  const eeprom = new avr8js.EEPROMMemoryBackend(512);
  new avr8js.AVREEPROM(cpu, eeprom, {
    ...avr8js.eepromConfig, eepromReadyInterrupt: 6, EECR: 0x3c, EEDR: 0x3d, EEARL: 0x3e, EEARH: 0x3f,
  });
  new avr8js.AVRWatchdog(cpu, { ...avr8js.watchdogConfig, WDTCSR: 0x41 }, clock);
  return { clock, ports, adc, eeprom };
}

for (const [name, build] of Object.entries({ atmega328p, attiny85 })) {
  const registers = REGISTERS[name];
  for (let run = 1; run <= runs; run++) {
    seed = run;
    hash = 0x811c9dc5;
    const cpu = new avr8js.CPU(new Uint16Array(0x1000), RAM);
    const { clock, ports, usart, adc, eeprom } = build(cpu);
    const read = adc.onADCRead;
    adc.onADCRead = (input) => (signal(11, input.type), read(input));
    for (let i = 0; i < adc.channelValues.length; i++) adc.channelValues[i] = i * 0.7;
    adc.aref = 3.3;
    ports.forEach((port, i) => port.addListener((value, old) => portSignal(i, value, old)));
    const reset = cpu.reset.bind(cpu);
    cpu.reset = () => (signal(12), reset());

    let register = registers[0];
    for (let step = 0; step < STEPS; step++) {
      changes = [];
      signals = [];
      const what = random() & 31;
      if (what < 12) {
        if (random() & 3) register = registers[random() % registers.length];
        const [a, b, c] = [random(), random(), random()];
        let value = [1 << (b & 7), (1 << (b & 7)) | (1 << (c & 7)), b & 0xff, b & c & 0xff][a & 3];
        if (NO_CLOCK_PIN.includes(register) && (value & 7) > 5) value &= ~4;
        cpu.writeData(register, value);
      } else if (what < 15) {
        mix(cpu.readData(registers[random() % registers.length]));
      } else if (what < 17) {
        const [a, b, c] = [random(), random(), random()];
        ports[a % ports.length].setPin(b & 7, !!(c & 1));
      } else if (what === 17) {
        const byte = random() & 0xff;
        if (usart) mix(usart.writeByte(byte) ? 1 : 0);
      } else if (what === 18) {
        cpu.data[0x5f] |= 0x80;
      } else {
        const [a, b] = [random(), random()];
        cpu.cycles += a & 3 ? 1 + (b & 3) : b & (0xffff >> (a >>> 4 & 15));
        cpu.tick();
      }
      mixSignals();
      cpu.data.forEach(mix);
      for (const n of [cpu.pc, cpu.cycles]) for (const s of [0, 8, 16, 24]) mix((n >>> s) & 0xff);
      for (const port of ports) for (let pin = 0; pin < 8; pin++) mix(port.pinState(pin));
      mix(clock.prescaler & 0xff);
    }
    eeprom.memory.forEach(mix);
    console.log(`${name} ${run} ${hash.toString(16).padStart(8, '0')}`);
  }
}
