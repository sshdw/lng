// Build-time research tool only. No calls from Cargo or LNG.
// Public-domain (CC0) sentences contributed to https://tatoeba.org/en/downloads
// https://downloads.tatoeba.org/exports/per_language/eng/eng_sentences_CC0.tsv.bz2
// https://downloads.tatoeba.org/exports/per_language/rus/rus_sentences_CC0.tsv.bz2
// Decompress the two archives as eng.tsv and rus.tsv in a scratch directory.
// Run "node tests/make-trigrams.mjs <scratch directory>" to regenerate the
// tables. Exports rotate weekly. To deliberately train on a newer export,
// pass --refresh and rerun detector and corpus tests before accepting it.
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const source = process.argv[2]
if (!source) throw Error('Pass a directory containing eng.tsv and rus.tsv')
const langs = [
  ['eng', 'abcdefghijklmnopqrstuvwxyz', 'da8dfb7921eb811424bbc4d28d2caf91d1a3858d7a80ee19522f36e90ccb0134'],
  ['rus', 'абвгдежзийклмнопрстуфхцчшщъыьэюяё', 'c6dd1bd81d48d56e1a832e5d435273e1f9246289f9ced0d4196fa866dcae3b9c'],
]

for (const [lang, alphabet, sha] of langs) {
  const tsv = readFileSync(join(source, lang + '.tsv'))
  const actual = createHash('sha256').update(tsv).digest('hex')
  if (actual !== sha && !process.argv.includes('--refresh')) {
    throw Error('Unexpected ' + lang + ' SHA-256 ' + actual)
  }
  // The 20% split by sentence ID is retained for development evaluation.
  // Save only character triplet presence, discarding counts and sentences.
  const size = alphabet.length + 1
  const bits = Buffer.alloc(Math.ceil(size ** 3 / 8))
  for (const line of tsv.toString().split(/\r?\n/)) {
    const [id, code, text] = line.split('\t')
    if (code !== lang || !text || id % 5 === 0) continue
    for (const w of text.toLowerCase().split(/[^\p{L}]+/u)) {
      if (w.length < 4 || w.length > 32) continue
      const word = Array.from(w, c => alphabet.indexOf(c) + 1)
      if (word.includes(0)) continue
      // Zero is the shared start/end sentinel.
      word.unshift(0)
      word.push(0)
      for (let i = 2; i < word.length; i++) {
        const k = (word[i-2] * size + word[i-1]) * size + word[i]
        bits[k >> 3] |= 1 << (k % 8)
      }
    }
  }
  console.log(lang, actual, bits.length, 'bytes')
  writeFileSync(new URL('../src/correction/' + lang + '.bin', import.meta.url), bits)
}
