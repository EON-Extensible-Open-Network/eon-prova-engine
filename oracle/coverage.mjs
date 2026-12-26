// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// What the comparison set really exercises, measured by running it on avr8js as
// published. Writes COVERAGE.md; everything in that file comes from the run.
//
//   node coverage.mjs            write COVERAGE.md
//   node coverage.mjs --check    fail unless COVERAGE.md is up to date

import fs from 'node:fs';
import path from 'node:path';
import { FORMS, formOf, UNDEFINED } from './lib/decode.mjs';
import { EV } from './lib/format.mjs';
import { Machine } from './lib/machine.mjs';
import { comparisonSet, loadProgram, ORACLE } from './lib/programs.mjs';

const VECTORS = [
  'RESET', 'INT0', 'INT1', 'PCINT0', 'PCINT1', 'PCINT2', 'WDT', 'TIMER2_COMPA', 'TIMER2_COMPB',
  'TIMER2_OVF', 'TIMER1_CAPT', 'TIMER1_COMPA', 'TIMER1_COMPB', 'TIMER1_OVF', 'TIMER0_COMPA',
  'TIMER0_COMPB', 'TIMER0_OVF', 'SPI_STC', 'USART_RX', 'USART_UDRE', 'USART_TX', 'ADC',
  'EE_READY', 'ANALOG_COMP', 'TWI', 'SPM_READY',
];

// ATmega328P, from the register summary of its datasheet.
const REGISTERS = Object.entries({
  PINB: 0x23, DDRB: 0x24, PORTB: 0x25, PINC: 0x26, DDRC: 0x27, PORTC: 0x28, PIND: 0x29,
  DDRD: 0x2a, PORTD: 0x2b, TIFR0: 0x35, TIFR1: 0x36, TIFR2: 0x37, PCIFR: 0x3b, EIFR: 0x3c,
  EIMSK: 0x3d, GPIOR0: 0x3e, EECR: 0x3f, EEDR: 0x40, EEARL: 0x41, EEARH: 0x42, GTCCR: 0x43,
  TCCR0A: 0x44, TCCR0B: 0x45, TCNT0: 0x46, OCR0A: 0x47, OCR0B: 0x48, GPIOR1: 0x4a,
  GPIOR2: 0x4b, SPCR: 0x4c, SPSR: 0x4d, SPDR: 0x4e, ACSR: 0x50, SMCR: 0x53, MCUSR: 0x54,
  MCUCR: 0x55, SPMCSR: 0x57, SPL: 0x5d, SPH: 0x5e, SREG: 0x5f, WDTCSR: 0x60, CLKPR: 0x61,
  PRR: 0x64, OSCCAL: 0x66, PCICR: 0x68, EICRA: 0x69, PCMSK0: 0x6b, PCMSK1: 0x6c,
  PCMSK2: 0x6d, TIMSK0: 0x6e, TIMSK1: 0x6f, TIMSK2: 0x70, ADCL: 0x78, ADCH: 0x79,
  ADCSRA: 0x7a, ADCSRB: 0x7b, ADMUX: 0x7c, DIDR0: 0x7e, DIDR1: 0x7f, TCCR1A: 0x80,
  TCCR1B: 0x81, TCCR1C: 0x82, TCNT1L: 0x84, TCNT1H: 0x85, ICR1L: 0x86, ICR1H: 0x87,
  OCR1AL: 0x88, OCR1AH: 0x89, OCR1BL: 0x8a, OCR1BH: 0x8b, TCCR2A: 0xb0, TCCR2B: 0xb1,
  TCNT2: 0xb2, OCR2A: 0xb3, OCR2B: 0xb4, ASSR: 0xb6, TWBR: 0xb8, TWSR: 0xb9, TWAR: 0xba,
  TWDR: 0xbb, TWCR: 0xbc, TWAMR: 0xbd, UCSR0A: 0xc0, UCSR0B: 0xc1, UCSR0C: 0xc2,
  UBRR0L: 0xc4, UBRR0H: 0xc5, UDR0: 0xc6,
});

const WGM8 = {
  0: 'normal', 1: 'phase correct PWM, TOP 0xFF', 2: 'CTC', 3: 'fast PWM, TOP 0xFF',
  5: 'phase correct PWM, TOP OCRnA', 7: 'fast PWM, TOP OCRnA',
};
const WGM16 = {
  0: 'normal', 1: 'phase correct 8 bit', 2: 'phase correct 9 bit', 3: 'phase correct 10 bit',
  4: 'CTC, TOP OCR1A', 5: 'fast PWM 8 bit', 6: 'fast PWM 9 bit', 7: 'fast PWM 10 bit',
  8: 'phase and frequency correct, TOP ICR1', 9: 'phase and frequency correct, TOP OCR1A',
  10: 'phase correct, TOP ICR1', 11: 'phase correct, TOP OCR1A', 12: 'CTC, TOP ICR1',
  14: 'fast PWM, TOP ICR1', 15: 'fast PWM, TOP OCR1A',
};
const EXTERNAL = { 6: 'external, falling', 7: 'external, rising' };
const CS01 = { 1: '/1', 2: '/8', 3: '/64', 4: '/256', 5: '/1024', ...EXTERNAL };
const CS2 = { 1: '/1', 2: '/8', 3: '/32', 4: '/64', 5: '/128', 6: '/256', 7: '/1024' };
const TIMERS = [
  { a: 0x44, b: 0x45, wgm: (d) => (d[0x44] & 3) | ((d[0x45] >> 1) & 4), modes: WGM8, clocks: CS01 },
  { a: 0x80, b: 0x81, wgm: (d) => (d[0x80] & 3) | ((d[0x81] >> 1) & 12), modes: WGM16, clocks: CS01 },
  { a: 0xb0, b: 0xb1, wgm: (d) => (d[0xb0] & 3) | ((d[0xb1] >> 1) & 4), modes: WGM8, clocks: CS2 },
];

const REFERENCES = ['AREF', 'AVCC', 'reserved', '1.1 V'];
const SENSE = ['low level', 'any edge', 'falling edge', 'rising edge'];

const tally = () => new Map();
const add = (map, key, n = 1) => map.set(key, (map.get(key) ?? 0) + n);

const forms = tally();
const branches = tally();
const skips = tally();
const vectors = tally();
const reads = tally();
const writes = tally();
const modes = [tally(), tally(), tally()];
const clocks = [tally(), tally(), tally()];
const outputs = tally();
const formats = tally();
const spiSettings = tally();
const adcInputs = tally();
const adcReferences = tally();
const eventKinds = tally();
const senses = tally();
const programs = [];
const formsByProgram = new Map();

for (const sketch of comparisonSet()) {
  const program = loadProgram(sketch);
  const m = new Machine(program.chip, program.flash, program.stimulus);
  const { cpu } = m;
  const uno = m.chip.timers !== 0;
  const own = new Set();
  formsByProgram.set(sketch.name, own);
  let interrupts = 0;

  // Count the accesses the program makes, not those inside peripherals: only
  // while an instruction is running.
  let running = false;
  let pcAfter = 0;
  const readData = cpu.readData.bind(cpu);
  const writeData = cpu.writeData.bind(cpu);
  const tick = cpu.tick.bind(cpu);
  cpu.readData = (address) => {
    if (running && uno) add(reads, address);
    return readData(address);
  };
  cpu.writeData = (address, value, mask) => {
    if (running && uno) add(writes, address);
    return writeData(address, value, mask);
  };
  cpu.tick = () => {
    running = false;
    pcAfter = cpu.pc;
    tick();
  };

  let previous = m.tcnt();
  while (cpu.cycles < program.runCycles) {
    const seen = m.events.length;
    m.applyDueStimuli();
    const pc = cpu.pc;
    const opcode = cpu.progMem[pc];
    const name = formOf(opcode);
    add(forms, name);
    own.add(name);
    running = true;
    const vector = m.step();

    const advance = pcAfter - pc;
    if (name === 'BRBS' || name === 'BRBC') {
      add(branches, `${name} ${'CZNVSHTI'[opcode & 7]} ${advance === 1 ? 'not taken' : 'taken'}`);
    } else if (['CPSE', 'SBRC', 'SBRS', 'SBIC', 'SBIS'].includes(name)) {
      add(skips, `${name} ${['no skip', 'skips one word', 'skips two words'][advance - 1]}`);
    }
    if (vector >= 0) {
      interrupts++;
      const label = uno ? VECTORS[vector / 2] : vector === 0x18 ? 'WDT (ATmega2560)' : `vector ${vector}`;
      add(vectors, label);
      if (label === 'INT0') add(senses, `INT0 ${SENSE[cpu.data[0x69] & 3]}`);
      if (label === 'INT1') add(senses, `INT1 ${SENSE[(cpu.data[0x69] >> 2) & 3]}`);
    }

    const d = cpu.data;
    for (let i = seen; i < m.events.length; i++) {
      const e = m.events[i];
      add(eventKinds, e.kind);
      if (e.kind === EV.TX) {
        const size = ((d[0xc2] >> 1) & 3) | (d[0xc1] & 4);
        add(formats, `${size === 7 ? 9 : 5 + size}${'N?EO'[d[0xc2] >> 4 & 3]}${d[0xc2] & 8 ? 2 : 1}`);
      } else if (e.kind === EV.SPI_START) {
        const c = d[0x4c];
        const rate = [4, 16, 64, 128][c & 3] / (d[0x4d] & 1 ? 2 : 1);
        add(spiSettings, `mode ${(c >> 2) & 3}, ${c & 32 ? 'LSB' : 'MSB'} first, /${rate}`);
      } else if (e.kind === EV.ADC_START) {
        const mux = d[0x7c] & 15;
        add(adcInputs, mux < 8 ? `ADC${mux}` : mux === 8 ? 'temperature' : mux === 14 ? '1.1 V' : mux === 15 ? 'ground' : `reserved ${mux}`);
        add(adcReferences, REFERENCES[d[0x7c] >> 6]);
      }
    }

    // A timer configuration counts as run when the counter's value changed
    // while it was in the registers.
    const now = m.tcnt();
    now.forEach((value, i) => {
      if (value === previous[i]) return;
      const t = TIMERS[i];
      const cs = d[t.b] & 7;
      if (!cs) return;
      const wgm = t.wgm(d);
      add(modes[i], wgm);
      add(clocks[i], cs);
      for (const [channel, shift] of [['A', 6], ['B', 4]]) {
        const com = (d[t.a] >> shift) & 3;
        if (com) add(outputs, `OC${i}${channel} mode ${com}`);
      }
    });
    previous = now;
  }
  programs.push({ name: sketch.name, chip: program.chip, instructions: m.instructions, cycles: cpu.cycles, interrupts });
}

const lines = [];
const out = (...text) => lines.push(...text);
const num = (n) => String(n ?? 0);
const list = (names) => (names.length ? names.map((n) => `\`${n}\``).join(', ') : 'none');
const table = (head, rows) => {
  out(`| ${head.join(' | ')} |`, `|${head.map(() => '---').join('|')}|`);
  for (const row of rows) out(`| ${row.join(' | ')} |`);
  out('');
};
const counted = (title, map, expected) => {
  const keys = expected ?? [...map.keys()].sort();
  table([title, 'Times'], keys.filter((k) => map.get(k)).map((k) => [k, num(map.get(k))]));
  if (expected) out(`Not covered: ${list(keys.filter((k) => !map.get(k)))}.`, '');
};

// REUSE-IgnoreStart
const HEADER = [
  '<!--',
  'SPDX-License-Identifier: AGPL-3.0-or-later',
  'SPDX-FileCopyrightText: 2026 EON contributors',
  '-->',
];
// REUSE-IgnoreEnd

out(
  ...HEADER,
  '',
  '# What the comparison set covers',
  '',
  'Written by `node coverage.mjs` from a run of every sketch in `sketches/` on',
  'avr8js 0.21.1 as published. Do not edit.',
  '',
  '## Programs',
  '',
);
table(
  ['Sketch', 'Chip', 'Instructions', 'Cycles', 'Interrupts entered'],
  programs.map((p) => [`\`${p.name}\``, p.chip, p.instructions, p.cycles, p.interrupts]),
);

const names = [...new Set(FORMS.map((f) => f.name))];
out('## Instructions', '', `avr8js decodes ${names.length} forms; ${names.filter((n) => forms.get(n)).length} of them ran.`, '');
const onlyMega = names.filter(
  (n) => forms.get(n) && programs.every((p) => p.chip !== 'atmega328p' || !formsByProgram.get(p.name).has(n)),
);
out(`Not executed: ${list(names.filter((n) => !forms.get(n)))}.`, '');
out(`Executed only by the ATmega2560 program: ${list(onlyMega)}.`, '');
out(`Words that are no instruction, executed: ${num(forms.get(UNDEFINED))}.`, '');
table(['Form', 'Times'], names.filter((n) => forms.get(n)).sort().map((n) => [`\`${n}\``, forms.get(n)]));

out('## Conditional branches', '');
const flags = [...'CZNVSHTI'];
table(
  ['Flag', 'BRBS taken', 'BRBS not taken', 'BRBC taken', 'BRBC not taken'],
  flags.map((f) => [
    f,
    ...['BRBS', 'BRBC'].flatMap((n) => ['taken', 'not taken'].map((t) => num(branches.get(`${n} ${f} ${t}`)))),
  ]),
);
out('## Skips', '');
table(
  ['Form', 'No skip', 'Skips one word', 'Skips two words'],
  ['CPSE', 'SBRC', 'SBRS', 'SBIC', 'SBIS'].map((n) => [
    n,
    ...['no skip', 'skips one word', 'skips two words'].map((t) => num(skips.get(`${n} ${t}`))),
  ]),
);

out('## Interrupts entered', '');
counted('Vector', vectors, VECTORS.slice(1));
if (vectors.get('WDT (ATmega2560)')) out(`ATmega2560 watchdog interrupt: ${vectors.get('WDT (ATmega2560)')}.`, '');
counted('External interrupt, sense', senses, ['INT0', 'INT1'].flatMap((i) => SENSE.map((s) => `${i} ${s}`)));

out('## Registers', '', 'Accesses made by instructions of the ATmega328P sketches (not by peripherals).', '');
table(
  ['Register', 'Read', 'Written'],
  REGISTERS.map(([n, a]) => [n, num(reads.get(a)), num(writes.get(a))]),
);
out(`Never read: ${list(REGISTERS.filter(([, a]) => !reads.get(a)).map(([n]) => n))}.`, '');
out(`Never written: ${list(REGISTERS.filter(([, a]) => !writes.get(a)).map(([n]) => n))}.`, '');

out('## Timers', '', 'Numbers are instructions after which the counter had another value than before.', '');
TIMERS.forEach((t, i) => {
  out(`### Timer ${i}`, '');
  const m = Object.keys(t.modes).map(Number);
  table(['Waveform mode', 'Times'], m.filter((k) => modes[i].get(k)).map((k) => [`${k}: ${t.modes[k]}`, modes[i].get(k)]));
  out(`Not covered: ${list(m.filter((k) => !modes[i].get(k)).map((k) => `${k}: ${t.modes[k]}`))}.`, '');
  const c = Object.keys(t.clocks).map(Number);
  table(['Clock', 'Times'], c.filter((k) => clocks[i].get(k)).map((k) => [t.clocks[k], clocks[i].get(k)]));
  out(`Not covered: ${list(c.filter((k) => !clocks[i].get(k)).map((k) => t.clocks[k]))}.`, '');
});
out('### Compare outputs', '');
counted(
  'Output and COM bits',
  outputs,
  [0, 1, 2].flatMap((i) => ['A', 'B'].flatMap((c) => [1, 2, 3].map((m) => `OC${i}${c} mode ${m}`))),
);

out('## Serial frames sent', '');
counted('Format', formats, [5, 6, 7, 8, 9].flatMap((s) => [...'NEO'].flatMap((p) => [1, 2].map((t) => `${s}${p}${t}`))));
out('## SPI transfers', '');
counted('Setting', spiSettings);
out('## ADC conversions', '');
counted('Input', adcInputs, ['ADC0', 'ADC1', 'ADC2', 'ADC3', 'ADC4', 'ADC5', 'ADC6', 'ADC7', 'temperature', '1.1 V', 'ground']);
counted('Reference', adcReferences, ['AREF', 'AVCC', '1.1 V']);
out('## Events in the records', '');
const kinds = Object.entries(EV);
table(['Event', 'Times'], kinds.filter(([, v]) => eventKinds.get(v)).map(([n, v]) => [n, eventKinds.get(v)]));
out(`Not covered: ${list(kinds.filter(([, v]) => !eventKinds.get(v)).map(([n]) => n))}.`, '');

const text = lines.join('\n').replace(/\n+$/, '\n');
const file = path.join(ORACLE, 'COVERAGE.md');
if (process.argv.includes('--check')) {
  if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== text) {
    console.error('COVERAGE.md is out of date: node coverage.mjs');
    process.exit(1);
  }
} else {
  fs.writeFileSync(file, text);
  console.log(`wrote ${file}`);
}
