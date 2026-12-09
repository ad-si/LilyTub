// Tells where in the pages the music played is when its volta and segno
// repeats are unfolded, as \articulate and \unfoldRepeats do, for the
// playback cursor: LilyPond code that the page has LilyTub include before
// the score (through -dinclude-settings), next to that of midi-scores.js,
// so that its handlers see the scores as they are added to their book.
//
// For the first score with pages, if its music has such repeats, the
// moments of its notes, rests and skips are found twice, with LilyPond's
// own iterators: as written, and with the repeats unfolded.  Repeats of
// other kinds are expanded into copies first, so that each played note is
// a music expression of its own, which a number tags.  The contexts keep
// none of their translators, only one that notes the moments, so that
// nothing is engraved or performed and no warning is given twice.
//
// REPEAT_MAP_FILE in the output directory then has a line with the length
// of the music as written and unfolded, in whole notes, and a line with a
// moment played and the moment written for each point where the music
// played jumps in the music written (as at the start, back to the start of
// a repeat and on to an alternative), until the next such point.

/** The file that REPEAT_MAP_CODE writes, next to the MIDI files. */
export const REPEAT_MAP_FILE = "lilytub-repeat-map.txt"

export const REPEAT_MAP_CODE = String.raw`#(let ((done #f))
   (define (midi-def? def)
     (eq? (ly:output-def-lookup def 'output-def-kind) 'midi))
   (define (volta? music)
     (or (music-is-of-type? music 'volta-repeated-music)
         (music-is-of-type? music 'segno-repeated-music)))
   (define (has-volta? music)
     (or (volta? music)
         (let ((element (ly:music-property music 'element)))
           (and (ly:music? element) (has-volta? element)))
         (any has-volta? (ly:music-property music 'elements))))
   ;; Repeats that are not volta or segno repeats, as the copies played.
   (define (expand music)
     (map-some-music
      (lambda (m)
        (and (music-is-of-type? m 'repeated-music)
             (not (volta? m))
             (expand (make-sequential-music ((@@ (lily) make-unfolded-set) m)))))
      music))
   ;; The music of a score has been through toplevel-music-functions,
   ;; whose precompute-music-length sets the length of each expression,
   ;; which unfolding or expanding a repeat changes; so the lengths that
   ;; can be computed again are unset (as in articulate.js).
   (define (unset-lengths! music)
     (music-map
      (lambda (m)
        (if (or (procedure? (ly:music-property m 'length-callback))
                (ly:duration? (ly:music-property m 'duration)))
            (ly:music-set-property! m 'length '()))
        m)
      music))
   (define (tag! music)
     (let ((n 0))
       (music-map
        (lambda (m)
          (if (ly:duration? (ly:music-property m 'duration))
              (begin
                (ly:music-set-property! m 'lilytub-onset n)
                (set! n (1+ n))))
          m)
        music)))
   ;; The tagged events of music as interpreted in the contexts of def,
   ;; as (moment . tag) in the order played.
   (define (onsets music def)
     (let* ((found '())
            (def (ly:output-def-clone def))
            (scope (ly:output-def-scope def))
            (names '()))
       (define (tracker context)
         (make-translator
          (listeners
           ((rhythmic-event translator event)
            (let ((tag (ly:event-property event 'lilytub-onset #f)))
              (if tag
                  (set! found
                        (cons (cons (ly:moment-main (ly:context-current-moment context)) tag)
                              found))))))))
       (module-for-each
        (lambda (name variable)
          (if (and (not (eq? name 'Global))
                   (variable-bound? variable)
                   (ly:context-def? (variable-ref variable)))
              (set! names (cons name names))))
        scope)
       (for-each
        (lambda (name)
          (let ((cdef (ly:output-def-lookup def name)))
            (ly:output-def-set-variable!
             def name
             (ly:context-def-modify
              cdef
              (ly:make-context-mod
               (cons (list 'consists tracker)
                     (map (lambda (translator) (list 'remove translator))
                          (ly:context-def-lookup cdef 'consists '()))))))))
        names)
       (let ((global (ly:make-global-context def)))
         (ly:make-global-translator global)
         (ly:interpret-music-expression music global))
       (reverse found)))
   ;; The contents of REPEAT_MAP_FILE for music laid out with def.
   (define (repeat-map music def)
     (let* ((tagged (tag! (unset-lengths! (expand (ly:music-deep-copy music)))))
            (written (make-hash-table))
            ;; Only volta and segno repeats are left to unfold: all of
            ;; them, as '(volta segno) would, but in one pass through the
            ;; music rather than one per type at each level of it.
            (unfolded (unset-lengths! (unfold-repeats '() (ly:music-deep-copy tagged))))
            (offset #f))
       (for-each
        (lambda (onset)
          (if (not (hashv-ref written (cdr onset)))
              (hashv-set! written (cdr onset) (car onset))))
        (onsets (ly:music-deep-copy tagged) def))
       (with-output-to-string
         (lambda ()
           (format #t "~a ~a\n"
                   (ly:moment-main (ly:music-length tagged))
                   (ly:moment-main (ly:music-length unfolded)))
           (for-each
            (lambda (onset)
              (let ((when (hashv-ref written (cdr onset))))
                (if (and when (not (and offset (= offset (- when (car onset))))))
                    (begin
                      (set! offset (- when (car onset)))
                      (format #t "~a ~a\n" (car onset) when)))))
            (onsets unfolded def))))))
   ;; Without a map, the cursor only goes astray where the repeats are
   ;; played unfolded: no failure here may fail the score.
   (define (write-map! music def)
     (let ((text (catch #t (lambda () (repeat-map music def)) (const #f))))
       (if text
           (let ((port (open-file "${REPEAT_MAP_FILE}" "w")))
             (display text port)
             (close-port port)))))
   (for-each
    (lambda (name)
      (let ((handler (ly:parser-lookup name)))
        (ly:parser-define! name
          (lambda args
            (let ((score (last args)))
              (if (and (not done) (ly:score? score) (not (ly:score-error? score)))
                  (let* ((defs (ly:score-output-defs score))
                         (layouts (remove midi-def? defs))
                         (music (ly:score-music score)))
                    (if (or (pair? layouts) (null? defs))
                        (begin
                          (set! done #t)
                          (if (and (ly:music? music) (has-volta? music))
                              (write-map! music (if (pair? layouts) (car layouts) $defaultlayout))))))))
            (apply handler args)))))
    '(toplevel-score-handler book-score-handler bookpart-score-handler)))
`

/** The map in REPEAT_MAP_FILE (a Uint8Array, or undefined where the
 * first score with pages has no repeats to unfold): `{ writtenLength,
 * unfoldedLength, points }`, with `points` `[{ played, written }]` in
 * whole notes, or null. */
export function repeatMap(bytes) {
  if (!bytes) return null
  const fraction = (text) => {
    const [numerator, denominator = "1"] = text.split("/")
    return Number(numerator) / Number(denominator)
  }
  const [lengths, ...lines] = new TextDecoder()
    .decode(bytes)
    .split("\n")
    .filter((line) => line.trim())
    .map((line) => line.trim().split(/\s+/).map(fraction))
  if (!lengths || lengths.length !== 2 || lengths.some((n) => !Number.isFinite(n))) return null
  const points = lines
    .filter((pair) => pair.length === 2 && pair.every(Number.isFinite))
    .map(([played, written]) => ({ played, written }))
  return points.length ? { writtenLength: lengths[0], unfoldedLength: lengths[1], points } : null
}

/** The timing of a MIDI file (see midi-timing.js) in the moments of the
 * pages rather than those played: through `map` (see `repeatMap`) where
 * the file is longer than the music written, closer to its length with
 * the repeats unfolded, so that it has them unfolded.  Otherwise `timing`
 * itself.  With the map, `stretchEnd(seconds)` is the moment written
 * where the music played then jumps elsewhere (as at the end of a first
 * alternative), or Infinity where it plays on to the end. */
export function writtenTiming(timing, map) {
  if (!timing || !map) return timing
  const { writtenLength, unfoldedLength, points } = map
  if (Math.abs(timing.endWholes - unfoldedLength) >= Math.abs(timing.endWholes - writtenLength)) return timing
  /** The index of the stretch of music being played at `played`. */
  const stretch = (played) => {
    let low = 0
    let high = points.length
    while (low < high) {
      const mid = (low + high) >> 1
      if (points[mid].played <= played) low = mid + 1
      else high = mid
    }
    return Math.max(0, low - 1)
  }
  const written = (played) => {
    const point = points[stretch(played)]
    return point.written + (played - point.played)
  }
  // The first time the moment is played: in the first stretch of music
  // played that holds it.
  const played = (wholes) => {
    for (const [i, point] of points.entries()) {
      const end = i + 1 < points.length ? points[i + 1].played : Infinity
      if (wholes >= point.written && wholes - point.written < end - point.played) {
        return point.played + (wholes - point.written)
      }
    }
    return wholes
  }
  return {
    endWholes: written(timing.endWholes),
    wholes: (seconds) => written(timing.wholes(seconds)),
    seconds: (wholes) => timing.seconds(played(wholes)),
    stretchEnd: (seconds) => {
      const i = stretch(timing.wholes(seconds))
      const next = points[i + 1]
      return next ? points[i].written + (next.played - points[i].played) : Infinity
    },
  }
}
