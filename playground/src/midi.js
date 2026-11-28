// A small player for the MIDI files LilyTub writes: notes become
// oscillator tones, channel 10 a burst of noise.  Enough to hear what a
// score sounds like, not a General MIDI synthesizer.

/** Reads a Standard MIDI File and returns its notes, each with start
 * time and duration in seconds, MIDI key, velocity and channel. */
export function parseMidi(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  let pos = 0
  const text = (n) => String.fromCharCode(...bytes.subarray(pos, (pos += n)))
  const u32 = () => ((pos += 4), view.getUint32(pos - 4))
  const u16 = () => ((pos += 2), view.getUint16(pos - 2))
  const vlq = () => {
    let value = 0
    for (;;) {
      const b = bytes[pos++]
      value = (value << 7) | (b & 0x7f)
      if (!(b & 0x80) || pos >= bytes.length) return value
    }
  }

  if (text(4) !== "MThd") throw new Error("not a MIDI file")
  const headerLength = u32()
  const headerEnd = pos + headerLength
  u16() // format
  const trackCount = u16()
  const division = u16()
  if (division & 0x8000) throw new Error("SMPTE time division is not supported")
  pos = headerEnd

  const events = [] // { tick, kind, ... } from all tracks
  for (let t = 0; t < trackCount && pos + 8 <= bytes.length; t++) {
    const id = text(4)
    const length = u32()
    const end = pos + length
    if (id !== "MTrk") {
      pos = end
      continue
    }
    let tick = 0
    let status = 0
    while (pos < end) {
      tick += vlq()
      let b = bytes[pos]
      if (b & 0x80) {
        status = b
        pos++
      }
      if (status === 0xff) {
        const type = bytes[pos++]
        const len = vlq()
        if (type === 0x51 && len === 3) {
          const tempo = (bytes[pos] << 16) | (bytes[pos + 1] << 8) | bytes[pos + 2]
          events.push({ tick, kind: "tempo", tempo })
        }
        pos += len
        status = 0
      } else if (status === 0xf0 || status === 0xf7) {
        pos += vlq()
        status = 0
      } else {
        const type = status & 0xf0
        const channel = status & 0x0f
        const a = bytes[pos++]
        const two = type !== 0xc0 && type !== 0xd0
        const v = two ? bytes[pos++] : 0
        if (type === 0x90 && v > 0) events.push({ tick, kind: "on", channel, key: a, velocity: v })
        else if (type === 0x80 || (type === 0x90 && v === 0)) events.push({ tick, kind: "off", channel, key: a })
      }
    }
    pos = end
  }

  // Tempo changes come first among events at the same tick.
  const order = { tempo: 0, off: 1, on: 2 }
  events.sort((x, y) => x.tick - y.tick || order[x.kind] - order[y.kind])
  let tempo = 500000
  let lastTick = 0
  let seconds = 0
  const sounding = new Map()
  const notes = []
  for (const event of events) {
    seconds += ((event.tick - lastTick) * tempo) / division / 1e6
    lastTick = event.tick
    if (event.kind === "tempo") {
      tempo = event.tempo
      continue
    }
    const id = event.channel * 128 + event.key
    const started = sounding.get(id)
    if (started) {
      started.duration = seconds - started.time
      sounding.delete(id)
    }
    if (event.kind === "on") {
      const note = { time: seconds, duration: 0.5, key: event.key, velocity: event.velocity, channel: event.channel }
      notes.push(note)
      sounding.set(id, note)
    }
  }
  return notes
}

export class MidiPlayer {
  constructor() {
    this.context = null
    this.output = null
    this.timer = null
    this.onEnded = null
  }

  get playing() {
    return this.output !== null
  }

  play(notes) {
    this.stop()
    this.context ??= new AudioContext()
    const context = this.context
    context.resume()
    const output = context.createGain()
    output.gain.value = 0.18
    output.connect(context.destination)
    this.output = output

    const noise = context.createBuffer(1, context.sampleRate * 0.3, context.sampleRate)
    const samples = noise.getChannelData(0)
    for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1

    const start = context.currentTime + 0.08
    let end = 0
    for (const note of notes) {
      const at = start + note.time
      const level = (note.velocity / 127) ** 1.5
      const gain = context.createGain()
      gain.connect(output)
      if (note.channel === 9) {
        const source = context.createBufferSource()
        source.buffer = noise
        const filter = context.createBiquadFilter()
        filter.type = note.key < 40 ? "lowpass" : "highpass"
        filter.frequency.value = note.key < 40 ? 180 : 2000 + (note.key - 40) * 150
        source.connect(filter).connect(gain)
        gain.gain.setValueAtTime(level, at)
        gain.gain.exponentialRampToValueAtTime(0.001, at + 0.25)
        source.start(at)
        source.stop(at + 0.3)
        end = Math.max(end, note.time + 0.3)
      } else {
        const frequency = 440 * 2 ** ((note.key - 69) / 12)
        const length = Math.max(note.duration, 0.05)
        const release = 0.12
        gain.gain.setValueAtTime(0, at)
        gain.gain.linearRampToValueAtTime(level, at + 0.01)
        gain.gain.exponentialRampToValueAtTime(level * 0.5 + 0.001, at + Math.min(length, 0.4))
        gain.gain.setValueAtTime(level * 0.5 + 0.001, at + length)
        gain.gain.exponentialRampToValueAtTime(0.0001, at + length + release)
        for (const [type, multiple, weight] of [["triangle", 1, 1], ["sine", 2, 0.25]]) {
          const oscillator = context.createOscillator()
          oscillator.type = type
          oscillator.frequency.value = frequency * multiple
          const partial = context.createGain()
          partial.gain.value = weight
          oscillator.connect(partial).connect(gain)
          oscillator.start(at)
          oscillator.stop(at + length + release + 0.02)
        }
        end = Math.max(end, note.time + length + release)
      }
    }
    this.timer = setTimeout(() => {
      this.stop()
      this.onEnded?.()
    }, (end + 0.2) * 1000)
  }

  stop() {
    clearTimeout(this.timer)
    this.timer = null
    if (this.output) {
      const output = this.output
      const now = this.context.currentTime
      output.gain.setTargetAtTime(0, now, 0.02)
      setTimeout(() => output.disconnect(), 150)
      this.output = null
    }
  }
}
