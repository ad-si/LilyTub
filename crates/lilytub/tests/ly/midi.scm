;;; MIDI output.  A performance comes into being only when a score is
;;; performed, so this covers just what can be reached without one.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The key of an error and the arguments of its message.
(define (caught thunk)
  (catch #t thunk (lambda args (list (car args) (cadddr args)))))

(t (ly:music-output? 1) (ly:music-output? (ly:make-output-def)))
(t (caught (lambda () (ly:performance-headers 1))))
(t (caught (lambda () (ly:performance-write 1 "a.midi" "name"))))
(t (caught (lambda () (ly:performance-write (ly:make-output-def) "a.midi" "name"))))
