// Transposes any score by a number of semitones, as \transpose would:
// LilyPond code that the page has LilyTub include before the score
// (through -dinclude-settings), so that the source needs no change and the
// point-and-click links still point into it.  The pages, the MIDI files
// and the PDF are all of the transposed music.
//
// Each score is replaced, as it is added to its book, by one with a
// transposed copy of its music (the music of a variable may be shared)
// and the same output definitions and header.  Bare music goes to the
// music handlers, which upstream's do not pass to the score handlers, so
// those transpose it too; the music is marked, so that it is not
// transposed twice where they do (as with add-midi.js).

/** The furthest the music can be transposed, in semitones either way. */
export const MAX_SEMITONES = 12

/** The pitch that c is transposed to for each number of semitones above
 * it within the octave, as `[step, alteration]`: the spelling whose key
 * (major, from C major) has the fewest accidentals. */
const SPELLINGS = [
  [0, 0], // c
  [1, -1 / 2], // des
  [1, 0], // d
  [2, -1 / 2], // es
  [2, 0], // e
  [3, 0], // f
  [3, 1 / 2], // fis
  [4, 0], // g
  [5, -1 / 2], // as
  [5, 0], // a
  [6, -1 / 2], // bes
  [6, 0], // b
]

const NAMES = ["C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"]

/** The name of the key that C major becomes when transposed by
 * `semitones`, such as "E♭". */
export const transposedKey = (semitones) => NAMES[((semitones % 12) + 12) % 12]

/** The pitch of `\transpose c PITCH` for `semitones`, as Scheme code. */
function targetPitch(semitones) {
  const octave = Math.floor(semitones / 12)
  const [step, alteration] = SPELLINGS[semitones - octave * 12]
  const alter = alteration === 0 ? "0" : alteration < 0 ? "-1/2" : "1/2"
  return `(ly:make-pitch ${octave} ${step} ${alter})`
}

/** The code that transposes every score by `semitones`, or "" for 0. */
export function transposeCode(semitones) {
  if (!Number.isInteger(semitones) || Math.abs(semitones) > MAX_SEMITONES) {
    throw new RangeError(`cannot transpose by ${semitones} semitones`)
  }
  if (semitones === 0) return ""
  return String.raw`#(let ((interval ${targetPitch(semitones)}))
   (define (transposed? music)
     (or (eq? (ly:music-property music 'lilytub-transposed) #t)
         (let ((element (ly:music-property music 'element)))
           (and (ly:music? element) (transposed? element)))
         (any transposed? (ly:music-property music 'elements))))
   (define (transpose music)
     (if (transposed? music)
         music
         (let ((result (ly:music-transpose (ly:music-deep-copy music) interval)))
           (ly:music-set-property! result 'lilytub-transposed #t)
           result)))
   (define (transpose-score score)
     (let ((music (ly:score-music score)))
       (if (or (ly:score-error? score) (not (ly:music? music)) (transposed? music))
           score
           (let ((new (ly:make-score (transpose music)))
                 (header (ly:score-header score)))
             (for-each (lambda (def) (ly:score-add-output-def! new def))
                       (ly:score-output-defs score))
             (if (module? header) (ly:score-set-header! new header))
             new))))
   (define (wrap! name convert)
     (let ((handler (ly:parser-lookup name)))
       (ly:parser-define! name
         (lambda args
           (let ((value (last args)))
             (apply handler (append (drop-right args 1) (list (convert value)))))))))
   (for-each
    (lambda (name)
      (wrap! name (lambda (score) (if (ly:score? score) (transpose-score score) score))))
    '(toplevel-score-handler book-score-handler bookpart-score-handler))
   (for-each
    (lambda (name)
      (wrap! name (lambda (music) (if (ly:music? music) (transpose music) music))))
    '(toplevel-music-handler book-music-handler bookpart-music-handler)))
`
}
