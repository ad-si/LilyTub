// The lilytub command lines of the playground's runs, shared by the
// WebAssembly engine (lilytub.js) and LilyTub Studio's native one
// (studio/src/engine.js).

/** Patches the SVG backend's `grob-cause`, `no-origin` and
 * `utf-8-string`, which output-svg.scm puts in its dispatch list when it
 * is loaded.  Each text string gets a `textLength`, the width LilyTub
 * gave it: LilyTub lays text out with Pango's hinted advances, as
 * upstream does, which differ from the fonts' own advances that the web
 * view draws with, so that the strings put side by side (as the parts of
 * a chord name are) would otherwise overlap or have gaps between them.
 * Their spaces are kept, as they are part of that width.
 *
 * `grob-cause` and `no-origin` open and close each grob's
 * point-and-click link:
 *
 * - The grobs that a grob caused (stems, flags, dots of a note head, …)
 *   get the link of that grob.  Upstream links only the grobs an event
 *   caused, so that selecting a note would highlight its head but not its
 *   stem.
 * - For the playback cursor, the links of note heads and rests (not of
 *   grace notes or multi-measure rests) get `data-when`, the moment of their column in whole
 *   notes ("3/8"), and the staves are put in `<g class="lilytub-staff">`
 *   and the bar lines in `<g class="lilytub-bar">`, with the moment of
 *   their column as `data-when`.  All get `data-system` and `data-score`,
 *   which number the systems and the scores in the order they are
 *   written.
 *
 * Only `ly:` procedures are at hand here, not those of `(lily)`. */
const SVG_PATCH = `(let* ((m (resolve-module '(lily output-svg)))
       (dispatch (module-ref m 'stencil-dispatch-alist))
       (link (module-ref m 'grob-cause))
       (systems (make-hash-table))
       (scores (make-hash-table))
       (closers '()))
  (define (source-grob grob)
    (let ((cause (ly:grob-property grob 'cause)))
      (if (ly:grob? cause) (source-grob cause) grob)))
  (define (has-interface? grob interface)
    (memq interface (ly:grob-interfaces grob)))
  (define (number table key)
    (or (hashq-ref table key)
        (let ((n (hash-count (const #t) table)))
          (hashq-set! table key n)
          n)))
  (define (system-attributes system)
    (format #f " data-system=\\"~a\\" data-score=\\"~a\\""
            (number systems system)
            (number scores (or (ly:grob-original system) system))))
  (define (column-moment grob)
    (let ((column (and (ly:item? grob) (ly:item-get-column grob))))
      (and (ly:grob? column)
           (let ((when (ly:grob-property column 'when)))
             (and (ly:moment? when)
                  (zero? (ly:moment-grace when))
                  (ly:moment-main when))))))
  (define (moment grob)
    (and (or (has-interface? grob 'note-head-interface)
             (has-interface? grob 'rest-interface))
         (column-moment grob)))
  (set-cdr! (assq 'grob-cause dispatch)
            (lambda (offset grob)
              (let* ((a (link offset (source-grob grob)))
                     (system (ly:grob-system grob))
                     (system (and (ly:grob? system) system)))
                (cond
                 ((not (string-null? a))
                  (set! closers (cons "</a>\\n" closers))
                  (let ((when (and system (moment grob))))
                    (if when
                        (string-append "<a data-when=\\"" (number->string when) "\\""
                                       (system-attributes system) (substring a 2))
                        a)))
                 ((and system (has-interface? grob 'staff-symbol-interface))
                  (set! closers (cons "</g>\\n" closers))
                  (string-append "<g class=\\"lilytub-staff\\"" (system-attributes system) ">\\n"))
                 ((and system (has-interface? grob 'bar-line-interface) (column-moment grob))
                  => (lambda (when)
                       (set! closers (cons "</g>\\n" closers))
                       (string-append "<g class=\\"lilytub-bar\\" data-when=\\"" (number->string when) "\\""
                                      (system-attributes system) ">\\n")))
                 (else
                  (set! closers (cons "" closers))
                  "")))))
  (set-cdr! (assq 'no-origin dispatch)
            (lambda ()
              (if (null? closers)
                  ""
                  (let ((closer (car closers)))
                    (set! closers (cdr closers))
                    closer))))
  (let ((utf-8-string (cdr (assq 'utf-8-string dispatch))))
    (define (width expr)
      (and (pair? expr)
           (case (car expr)
             ((glyph-string) (apply + (map car (list-ref expr 5))))
             ((translate-stencil)
              (let ((w (width (caddr expr))))
                (and w (+ (caadr expr) w))))
             ((combine-stencil)
              (let loop ((rest (cdr expr)) (widest #f))
                (if (null? rest)
                    widest
                    (let ((w (width (car rest))))
                      (loop (cdr rest) (if (and w (or (not widest) (> w widest))) w widest))))))
             (else #f))))
    (set-cdr! (assq 'utf-8-string dispatch)
              (lambda (description string orig)
                (let* ((text (utf-8-string description string orig))
                       (w (width orig))
                       (tspan (string-contains text "<tspan>")))
                  (if (and w tspan (string-prefix? "<text " text))
                      (string-append
                       "<text textLength=\\"" (ly:format "~4f" w) "\\""
                       (substring text 5 tspan)
                       "<tspan xml:space=\\"preserve\\">"
                       (substring text (+ tspan 7)))
                      text))))))`

/** Where the WebAssembly engine puts a run's files: the score, the
 * settings included before it and the output files' path without the
 * extension.  They never change, so neither do the arguments of a format,
 * which is what lets one start-up snapshot serve every run with that
 * format (see lilytub.js). */
export const WORK_PATHS = {
  score: "/work/score.ly",
  settings: "/work/settings.ly",
  output: "/work/score",
}

/** The arguments of a run that writes `format` ("svg" or "pdf"), with
 * the files at `paths` (see `WORK_PATHS`) and the directories `includes`
 * added to the search path for `\include`. */
export function formatArgs(format, crop, paths = WORK_PATHS, includes = []) {
  const args = {
    // Also writes score.cropped.svg: all systems, without the pages, with
    // the vertical spacing of the page layout between them.  The
    // point-and-click links (textedit:///work/score.ly:line:char:column)
    // let the page select a grob's source when it is clicked.
    svg: ["--svg", "-dcrop-spaced", "-e", SVG_PATCH],
    // Written by the krilla backend.  Point-and-click links would point
    // into the engine's working directory.  -dcrop-spaced would select the
    // PS backend (for its cropped PNG), which needs Ghostscript, so the
    // backend is given explicitly.
    pdf: [...(crop ? ["--pdf", "-dbackend=krilla", "-dcrop-spaced"] : ["--pdf"]), "-dno-point-and-click"],
  }[format]
  if (!args) throw new Error(`unknown output format: ${format}`)
  return [
    "lilytub",
    ...args,
    ...includes.flatMap((dir) => ["-I", dir]),
    `-dinclude-settings=${paths.settings}`,
    "-o",
    paths.output,
    paths.score,
  ]
}

/** Whether a line of a run's log is left out, being about what the
 * playground asks for, not about the score. */
export function ignoredLogLine(line, crop) {
  // With -dcrop-spaced, as with -dcrop, upstream adds PNG to the formats
  // of the cropped file and then warns that the SVG backend cannot write
  // it.
  if (line === "warning: ignoring unsupported formats (png)") return true
  // The same for the krilla backend.
  return crop && line.startsWith("warning: the krilla backend only writes PDF;")
}
