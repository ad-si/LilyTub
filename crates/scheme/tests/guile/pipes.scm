;; (ice-9 popen), whose shell commands run with /bin/sh.

(use-modules (ice-9 popen) (ice-9 rdelim))

(define (show x) (write x) (newline))

(let* ((port (open-input-pipe "echo one; echo two; exit 3"))
       (first (read-line port))
       (second (read-line port)))
  (show (list first second (eof-object? (read-line port))))
  (show (status:exit-val (close-pipe port))))
(let ((port (open-pipe* OPEN_READ "printf" "%s-%s" "a" "b")))
  (show (read-line port))
  (show (status:exit-val (close-pipe port))))
(let ((port (open-output-pipe "cat > /dev/null")))
  (display "discarded\n" port)
  (show (status:exit-val (close-pipe port))))
(show (status:exit-val (close-pipe (open-input-pipe "exit 127"))))
