// Tells which MIDI files come from which score: LilyPond code that the
// page has LilyTub include before the score (through -dinclude-settings),
// before that of articulate.js and add-midi.js, so that its handlers run
// last and see the scores as they are added to their book, with the \midi
// blocks that add-midi.js gave them and as articulate.js split them.
//
// A score writes one MIDI file per \midi block, numbered on from those of
// the scores before it, so the number of MIDI files does not tell the
// number of scores they are of.  For each score with \midi blocks, in
// order, a line with their number is appended to MIDI_SCORES_FILE in the
// output directory.

/** The file that MIDI_SCORES_CODE writes, next to the MIDI files. */
export const MIDI_SCORES_FILE = "lilytub-midi-scores.txt"

export const MIDI_SCORES_CODE = String.raw`#(for-each
  (lambda (name)
    (let ((handler (ly:parser-lookup name)))
      (ly:parser-define! name
        (lambda args
          (let ((score (last args)))
            (if (and (ly:score? score) (not (ly:score-error? score)))
                (let ((midis (length (filter (lambda (def)
                                               (eq? (ly:output-def-lookup def 'output-def-kind) 'midi))
                                             (ly:score-output-defs score)))))
                  (if (positive? midis)
                      (let ((port (open-file "${MIDI_SCORES_FILE}" "a")))
                        (display midis port)
                        (newline port)
                        (close-port port))))))
          (apply handler args)))))
  '(toplevel-score-handler book-score-handler bookpart-score-handler))
`

/** The number of MIDI files of each score that has any, in order, from
 * the contents of MIDI_SCORES_FILE (a Uint8Array, or undefined where no
 * score has a \midi block). */
export function midiScores(bytes) {
  if (!bytes) return []
  return new TextDecoder()
    .decode(bytes)
    .split("\n")
    .filter((line) => line.trim())
    .map(Number)
}
