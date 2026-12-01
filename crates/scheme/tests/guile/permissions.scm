;; File permissions, which Windows does not have.

(let ((name (string-append (or (getenv "TMPDIR") "/tmp") "/lilytub-perms-test-" (number->string (getpid)))))
  (close-port (open name (logior O_WRONLY O_CREAT O_EXCL) #o640))
  (write (logand (stat:perms (stat name)) #o777))
  (newline)
  (delete-file name))
