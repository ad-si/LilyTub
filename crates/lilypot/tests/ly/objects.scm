;;; Objects the parser builds: output definitions, context modifications,
;;; music functions, scores, books.  Uses nothing from the Scheme runtime.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; output definitions
(define od (ly:make-output-def))
(ly:output-def-set-variable! od 'foo 42)
(ly:output-def-set-variable! od 'name "paper")
(t (ly:output-def? od) (ly:output-def? 1) (ly:output-def-lookup od 'foo) (ly:output-def-lookup od 'bar)
   (ly:output-def-lookup od 'bar 'dflt) (ly:output-def-parent od) (ly:output-def-parent od 'none))
(define od2 (ly:output-def-clone od))
(ly:output-def-set-variable! od2 'foo 43)
(t (ly:output-def-lookup od 'foo) (ly:output-def-lookup od2 'foo) (ly:output-def-lookup od2 'name) (eq? od od2))
(t (module? (ly:output-def-scope od)) (ly:paper-get-number od 'foo))
(t (sort (map car (ly:module->alist (ly:output-def-scope od)))
         (lambda (a b) (string<? (symbol->string a) (symbol->string b)))))
(t (ly:output-description od) (ly:output-find-context-def od))

;; context modifications
(define cm (ly:make-context-mod '((consists "Foo_engraver") (assign bar 1))))
(ly:add-context-mod cm '(remove "Bar_engraver"))
(t (ly:context-mod? cm) (ly:context-mod? od) (ly:get-context-mods cm) cm (ly:get-context-mods (ly:make-context-mod)))

;; music functions
(define mf (ly:make-music-function (list (cons integer? 0) integer? (cons string? "dflt") symbol?)
                                   (lambda (n s sym) (+ n (string-length s)))))
(t (ly:music-function? mf) (ly:music-function? car) (procedure? mf) (mf 1 'x) (mf 1 "ab" 'x)
   (length (ly:music-function-signature mf)) (procedure? (ly:music-function-extract mf)))
(define mf2 (ly:make-music-function (list list? (cons number? 7) (cons symbol? 'dflt) (cons string? "s"))
                                    (lambda args args)))
(t (mf2) (mf2 1) (mf2 1 'a) (mf2 1 'a "x"))
(t (catch #t (lambda () (mf2 1 "x")) (lambda (key . args) key)) (catch #t (lambda () (mf2 'a)) (lambda (key . args) key)))

;; scores
(define note (ly:make-music (list (cons 'name 'NoteEvent) (cons 'types '(event note-event rhythmic-event))
                                  (cons 'pitch (ly:make-pitch 0 0)) (cons 'duration (ly:make-duration 2)))))
(define sc (ly:make-score note))
(t (ly:score? sc) (ly:score? note) (eq? (ly:score-music sc) note) (ly:score-error? sc) (ly:score-output-defs sc) (ly:score-header sc))
(ly:score-add-output-def! sc od)
(t (length (ly:score-output-defs sc)) (eq? (car (ly:score-output-defs sc)) od))

;; books
(define bk (ly:make-book od #f sc))
(t (ly:book? bk) (ly:book? sc) (length (ly:book-scores bk)) (ly:book-header bk) (eq? (ly:book-paper bk) od) (ly:book-book-parts bk))
(define sc2 (ly:make-score (ly:music-deep-copy note)))
(ly:book-add-score! bk sc2)
(t (length (ly:book-scores bk)) (eq? (car (ly:book-scores bk)) sc2))
(define part (ly:make-book-part (list sc)))
(ly:book-add-bookpart! bk part)
(t (length (ly:book-book-parts bk)) (length (ly:book-scores bk)) (ly:book-paper part) (ly:output-def? (ly:book-paper part))
   (eq? (ly:output-def-parent (ly:book-paper part)) od) (ly:output-def-lookup (ly:book-paper part) 'foo))
(t (ly:page-marker? (ly:make-page-permission-marker 'page-break-permission 'force)) (ly:page-marker? (ly:make-page-label-marker 'here)) (ly:page-marker? 1))
