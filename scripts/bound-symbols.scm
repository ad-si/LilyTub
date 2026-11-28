;;; Prints every symbol from a token file (one token per line) that is
;;; bound in the current environment.  Run under both Guile and
;;; lilypot-scheme to find Guile bindings LilyPot is missing:
;;;
;;;   guile --no-auto-compile -s scripts/bound-symbols.scm TOKENS > guile.txt
;;;   lilypot-scheme scripts/bound-symbols.scm TOKENS > lilypot.txt
;;;   comm -23 guile.txt lilypot.txt

(use-modules (ice-9 rdelim)
             (ice-9 format)
             (ice-9 optargs)
             (ice-9 regex)
             (ice-9 receive)
             (ice-9 match)
             (ice-9 pretty-print)
             (ice-9 hash-table)
             (ice-9 session)
             (ice-9 list)
             (ice-9 binary-ports)
             (ice-9 textual-ports)
             (ice-9 iconv)
             (ice-9 string-fun)
             (ice-9 control)
             (ice-9 popen)
             (ice-9 and-let-star)
             (ice-9 arrays)
             (oop goops)
             (srfi srfi-1)
             (srfi srfi-2)
             (srfi srfi-9)
             (srfi srfi-11)
             (srfi srfi-13)
             (srfi srfi-14)
             (srfi srfi-26)
             (srfi srfi-39)
             (rnrs bytevectors))

(define token-file (cadr (command-line)))

(call-with-input-file token-file
  (lambda (port)
    (let loop ()
      (let ((line (read-line port)))
        (if (not (eof-object? line))
            (begin
              (if (and (> (string-length line) 0)
                       (defined? (string->symbol line)))
                  (begin (display line) (newline)))
              (loop)))))))
