// Gives each score a \midi block, so that a file without one can be
// played, as with `lilytub play`: LilyPond code that the page has LilyTub
// include before the score (through -dinclude-settings), after that of
// articulate.js, so that its handlers run first and \articulate also gets
// the scores it gave a \midi block.
//
// The page includes it only for a source with no \midi block at all
// (`hasMidiBlock`).  A file with one decides itself what is played: it
// often has a score with only a \layout block for the pages and another
// with only a \midi block (and \articulate or \unfoldRepeats) for the
// sound, and the first must not be played as well.  `lilytub play` does
// the same for each book, when the book is processed; the page decides
// from the source instead, before the run, since \articulate splits the
// scores as they are added to their book.
//
// Unlike MIDI_SETTINGS in crates/lilytub/src/audio.rs, which writes no
// pages, a score with no output definitions gets a \layout block as well,
// as it would be laid out with the default one, which an output definition
// of its own replaces.  The score handlers get the scores of \score blocks;
// the music handlers make scores of bare music themselves (with
// collect-music-aux), so they are replaced by ones that pass those to the
// score handlers.

import { usesCommand } from "./commands.js"

/** Whether `source` has a \midi block of its own.  `tree` is the editor's
 * syntax tree, if given (see `usesCommand`). */
export const hasMidiBlock = (source, tree) => usesCommand(source, "\\midi", tree)

export const ADD_MIDI_CODE = String.raw`#(let ()
   (define (midi-def? def)
     (eq? (ly:output-def-lookup def 'output-def-kind) 'midi))
   (define (add-midi! score)
     (if (and (ly:score? score) (not (ly:score-error? score)))
         (let ((defs (ly:score-output-defs score)))
           (if (null? defs)
               (ly:score-add-output-def! score (ly:output-def-clone $defaultlayout)))
           (if (not (any midi-def? defs))
               (ly:score-add-output-def! score (ly:output-def-clone $defaultmidi))))))
   (for-each
    (lambda (name)
      (let ((handler (ly:parser-lookup name)))
        (ly:parser-define! name
          (lambda args
            (add-midi! (last args))
            (apply handler args)))))
    '(toplevel-score-handler book-score-handler bookpart-score-handler))
   (ly:parser-define! 'toplevel-music-handler
     (lambda (music)
       (collect-music-aux (ly:parser-lookup 'toplevel-score-handler) music)))
   (for-each
    (lambda (pair)
      (ly:parser-define! (car pair)
        (lambda (book music)
          (collect-music-aux
           (lambda (score) ((ly:parser-lookup (cdr pair)) book score))
           music))))
    '((book-music-handler . book-score-handler)
      (bookpart-music-handler . bookpart-score-handler))))
`
