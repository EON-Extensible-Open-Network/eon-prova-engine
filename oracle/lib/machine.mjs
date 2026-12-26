// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// avr8js (as published, or patched: see variant.mjs), wired into a chip, driven by a stimulus, with every
// observable effect logged. Nothing here changes what avr8js does: it uses the
// public callbacks, and where there is none it wraps a method of one instance
// and calls the original.

import { FNV_OFFSET, FNV_PRIME, fnv1a } from './fnv.mjs';
import { EV } from './format.mjs';
import { STIM } from './stimulus.mjs';
import { loadVariant } from './variant.mjs';

export const CLOCK_HZ = 16_000_000;

export const CHIPS = {
  atmega328p: { id: 1, flashBytes: 0x8000, sram: 0x800, timers: 3 },
  // The CPU of an ATmega2560, with no peripheral but the watchdog.
  'atmega2560-cpu': { id: 2, flashBytes: 0x40000, sram: 0x2100, timers: 0 },
};

const TCNT_ADDRESSES = [0x46, 0x84, 0xb2]; // TCNT0, TCNT1L, TCNT2

// What a read of TCNTn at `cycles` would return, without changing the timer.
// The counterpart of AVRTimer.count(), minus every effect.
export function logicalTcnt(t, cycles) {
  if (t.tcntUpdated) return t.tcntNext;
  const { divider } = t;
  const delta = cycles - t.lastCycle;
  if (!(divider && delta >= divider)) return t.tcnt;
  let n = Math.floor(delta / divider);
  const { timerMode, TOP } = t;
  const phaseCorrect = timerMode === 1 || timerMode === 4;
  if (!phaseCorrect) return (t.tcnt + n) % (TOP + 1);
  let value = t.tcnt;
  let up = t.countingUp;
  if (!value && !TOP) n = 0;
  for (; n > 0; n--) {
    if (up) {
      value++;
      if (value === TOP) up = false;
    } else {
      value--;
      if (!value) up = true;
    }
  }
  return value & t.MAX;
}

export class Machine {
  constructor(chipName, flash, stimulus, variant = loadVariant('original')) {
    const { avr8js } = variant;
    this.variant = variant;
    this.avr8js = avr8js;
    const chip = CHIPS[chipName];
    if (!chip) throw new Error(`unknown chip ${chipName}`);
    this.chip = chip;
    this.stimulus = stimulus;
    this.nextStimulus = 0;
    this.instructions = 0;
    this.events = [];

    const progMem = new Uint16Array(chip.flashBytes / 2);
    new Uint8Array(progMem.buffer).set(flash.subarray(0, chip.flashBytes));
    const cpu = new avr8js.CPU(progMem, chip.sram);
    this.cpu = cpu;
    this.dataLen = cpu.data.length;

    // Only PCIFR is hooked by more than one peripheral (the three ports), and its
    // handler serves all of them, so this order decides no register's behaviour
    // (selfcheck.mjs proves it). It does decide one thing: the PORT listeners are
    // added here, before any timer listens for its external clock, so a pin change
    // is logged before whatever it causes.
    const clock = new avr8js.AVRClock(cpu, CLOCK_HZ, avr8js.clockConfig);
    this.clock = clock;
    this.ports = [];
    this.timers = [];
    if (chip.timers) {
      this.ports = [avr8js.portBConfig, avr8js.portCConfig, avr8js.portDConfig].map(
        (config) => new avr8js.AVRIOPort(cpu, config),
      );
      this.timers = [avr8js.timer0Config, avr8js.timer1Config, avr8js.timer2Config].map(
        (config) => new avr8js.AVRTimer(cpu, config),
      );
      this.#usart();
      this.#spi();
      this.#twi();
      this.#adc();
      this.#eeprom();
      this.#ports();
      this.watchdog = new avr8js.AVRWatchdog(cpu, avr8js.watchdogConfig, clock);
    } else {
      this.watchdog = new avr8js.AVRWatchdog(
        cpu,
        { ...avr8js.watchdogConfig, watchdogInterrupt: 0x18 },
        clock,
      );
    }

    const reset = cpu.reset.bind(cpu);
    cpu.reset = () => {
      this.#log(EV.WDT_RESET);
      reset();
    };
  }

  #log(kind, a = 0, b = 0, c = 0, d = 0) {
    this.events.push({ cycle: this.cpu.cycles, kind, a: a & 255, b: b & 255, c: c & 255, d: d >>> 0 });
  }

  #ports() {
    this.ports.forEach((port, index) => {
      port.addListener((value) => {
        this.#log(EV.PORT, index, value, this.cpu.data[port.portConfig.DDR]);
      });
    });
  }

  #usart() {
    const { avr8js } = this;
    const usart = new avr8js.AVRUSART(this.cpu, avr8js.usart0Config, CLOCK_HZ);
    this.usart = usart;
    // `began`: where the frame begins. Only the patched variant says it, and it is earlier than now for a byte
    // that waited in UDR: its event runs at the end of an instruction.
    usart.onByteTransmit = (byte, began = this.cpu.cycles) => {
      const ninth = this.cpu.data[0xc1] & 1; // TXB8 in UCSR0B
      this.#log(EV.TX, 0, byte, ninth, this.cpu.cycles - began);
    };
    usart.onRxComplete = () => this.#log(EV.RX_DONE, 0, usart.rxByte);
  }

  #spi() {
    const { avr8js } = this;
    const spi = new avr8js.AVRSPI(this.cpu, avr8js.spiConfig, CLOCK_HZ);
    this.spi = spi;
    const { answers, xor } = this.stimulus.spi;
    let next = 0;
    spi.onTransfer = (mosi) => {
      const miso = next < answers.length ? answers[next++] : (mosi ^ xor) & 255;
      this.#log(EV.SPI_START, 0, mosi, miso);
      return miso;
    };
    const complete = spi.completeTransfer.bind(spi);
    spi.completeTransfer = (byte) => {
      this.#log(EV.SPI_DONE, 0, byte);
      complete(byte);
    };
  }

  // The TWI master talks to register files: the first byte written after the
  // address sets the register pointer, further bytes are stored there (a byte at
  // or above the write limit is refused with NACK), reads return registers from
  // the pointer on. Answers are given at once, inside the call.
  #twi() {
    const { avr8js } = this;
    const twi = new avr8js.AVRTWI(this.cpu, avr8js.twiConfig, CLOCK_HZ);
    this.twi = twi;
    const devices = new Map(
      this.stimulus.devices.map((d) => [
        d.address,
        { registers: d.registers.slice(), writeLimit: d.writeLimit, pointer: 0 },
      ]),
    );
    let device = null;
    let first = false;
    twi.eventHandler = {
      start: (repeated) => {
        this.#log(EV.TWI_START, repeated ? 1 : 0);
        twi.completeStart();
      },
      stop: () => {
        this.#log(EV.TWI_STOP);
        device = null;
        twi.completeStop();
      },
      connectToSlave: (address, write) => {
        device = devices.get(address) ?? null;
        first = write;
        this.#log(EV.TWI_CONNECT, address, write ? 1 : 0, device ? 1 : 0);
        twi.completeConnect(!!device);
      },
      writeByte: (byte) => {
        let ack = false;
        if (device) {
          if (first) {
            device.pointer = byte;
            first = false;
            ack = true;
          } else if (device.pointer < device.writeLimit) {
            device.registers[device.pointer] = byte;
            device.pointer = (device.pointer + 1) & 255;
            ack = true;
          }
        }
        this.#log(EV.TWI_WRITE, 0, byte, ack ? 1 : 0);
        twi.completeWrite(ack);
      },
      readByte: (ack) => {
        let byte = 0xff;
        if (device) {
          byte = device.registers[device.pointer];
          device.pointer = (device.pointer + 1) & 255;
        }
        this.#log(EV.TWI_READ, 0, byte, ack ? 1 : 0);
        twi.completeRead(byte);
      },
    };
  }

  #adc() {
    const { avr8js } = this;
    const adc = new avr8js.AVRADC(this.cpu, avr8js.adcConfig);
    this.adc = adc;
    const read = adc.onADCRead;
    adc.onADCRead = (input) => {
      this.#log(EV.ADC_START, input.type, input.channel ?? 0);
      read(input);
    };
    const complete = adc.completeADCRead.bind(adc);
    adc.completeADCRead = (value) => {
      this.#log(EV.ADC_DONE, 0, 0, 0, value);
      complete(value);
    };
  }

  #eeprom() {
    const { avr8js } = this;
    const memory = new avr8js.EEPROMMemoryBackend(1024);
    this.eepromMemory = memory.memory;
    const backend = {
      readMemory: (address) => {
        const value = memory.readMemory(address);
        this.#log(EV.EE_READ, 0, value, 0, address);
        return value;
      },
      eraseMemory: (address) => {
        this.#log(EV.EE_ERASE, 0, 0, 0, address);
        memory.eraseMemory(address);
      },
      writeMemory: (address, value) => {
        memory.writeMemory(address, value);
        this.#log(EV.EE_WRITE, 0, value, memory.memory[address] ?? 0, address);
      },
    };
    this.eeprom = new avr8js.AVREEPROM(this.cpu, backend, avr8js.eepromConfig);
  }

  applyDueStimuli() {
    const { events } = this.stimulus;
    while (this.nextStimulus < events.length && events[this.nextStimulus].cycle <= this.cpu.cycles) {
      const e = events[this.nextStimulus++];
      if (!this.chip.timers) throw new Error('this chip takes no stimulus');
      if (e.kind === STIM.PIN) this.ports[e.a].setPin(e.b, !!e.c);
      else if (e.kind === STIM.RX) {
        const accepted = this.usart.writeByte(e.c) === true;
        this.#log(EV.RX_OFFER, e.a, e.c, accepted ? 1 : 0);
      } else if (e.kind === STIM.ADC) this.adc.channelValues[e.a] = e.value;
      else if (e.kind === STIM.AVCC) this.adc.avcc = e.value;
      else if (e.kind === STIM.AREF) this.adc.aref = e.value;
    }
  }

  // One step: due stimuli, one instruction, then tick(): due clock events (at
  // most one in `original`, every due one in `patched`, see D12), then at most
  // one interrupt entry. Returns the vector entered, or -1.
  //
  // Entering an interrupt is the only thing in tick() that moves the cycle
  // counter, by 2: no clock event of these peripherals does, and a watchdog
  // reset leaves it alone. (The EEPROM's halts are in a write hook, inside the
  // instruction.) Anything else is a fault of this recorder.
  step() {
    this.applyDueStimuli();
    this.avr8js.avrInstruction(this.cpu);
    const before = this.cpu.cycles;
    this.cpu.tick();
    this.instructions++;
    const moved = this.cpu.cycles - before;
    if (moved !== 0 && moved !== 2) throw new Error(`tick() moved the cycle counter by ${moved}`);
    return moved ? this.cpu.pc : -1;
  }

  tcnt() {
    return this.timers.map((t) => logicalTcnt(t, this.cpu.cycles));
  }

  // data[0..RAMEND] with the lazily stored TCNT bytes replaced by zero.
  canonicalData() {
    const copy = this.cpu.data.slice();
    if (this.chip.timers) for (const a of TCNT_ADDRESSES) copy[a] = 0;
    return copy;
  }

  stateHash() {
    const { cpu } = this;
    const { data } = cpu;
    const saved = [0, 0, 0];
    const masked = this.chip.timers !== 0;
    if (masked) {
      for (let i = 0; i < 3; i++) {
        saved[i] = data[TCNT_ADDRESSES[i]];
        data[TCNT_ADDRESSES[i]] = 0;
      }
    }
    let h = fnv1a(data, FNV_OFFSET);
    if (masked) for (let i = 0; i < 3; i++) data[TCNT_ADDRESSES[i]] = saved[i];
    const byte = (x) => {
      h = Math.imul(h ^ (x & 255), FNV_PRIME) >>> 0;
    };
    for (const t of this.tcnt()) {
      byte(t);
      byte(t >>> 8);
    }
    const word = (x) => {
      for (let k = 0; k < 4; k++) byte(x >>> (8 * k));
    };
    word(cpu.pc >>> 0);
    word(cpu.cycles % 0x100000000);
    word(Math.floor(cpu.cycles / 0x100000000));
    return h >>> 0;
  }
}
