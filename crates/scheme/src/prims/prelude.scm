;;; Definitions that are simplest to express in Scheme itself.

;; The read options interface, as defined by `define-option-interface'
;; in boot-9.scm.  `read-set!' is a rewrite in derived.rs.
(define read-options
  (case-lambda
    (() (read-options-interface))
    ((arg)
     (if (list? arg)
         (begin (read-options-interface arg) (read-options-interface))
         (for-each
          (lambda (option)
            (apply (lambda (name value documentation)
                     (display name)
                     (let ((len (string-length (symbol->string name))))
                       (when (< len 16)
                         (display #\tab)
                         (when (< len 8)
                           (display #\tab))))
                     (display #\tab)
                     (display value)
                     (display #\tab)
                     (display documentation)
                     (newline))
                   option))
          (read-options-interface #t))))))
(define (read-enable . flags)
  (read-options-interface (append flags (read-options-interface)))
  (read-options-interface))
(define (read-disable . flags)
  (let ((options (read-options-interface)))
    (for-each (lambda (flag) (set! options (delq! flag options)))
              flags)
    (read-options-interface options)
    (read-options-interface)))

;; boot-9.scm.
(define-syntax-rule (add-to-load-path elt)
  "Add ELT to Guile's load path, at compile-time and at run-time."
  (eval-when (expand load eval)
    (set! %load-path (cons elt (delete elt %load-path)))))
