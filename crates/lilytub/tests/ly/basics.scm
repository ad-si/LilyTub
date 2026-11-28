;;; Value types implemented in the engine: moments, pitches, durations,
;;; property objects and ly:format.  Uses nothing from the Scheme runtime,
;;; so it can run before lily.scm is loadable.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

(define (try thunk) (catch #t thunk (lambda (key . args) key)))

;; moments
(t (ly:make-moment 1 4) (ly:make-moment 3/8) (ly:make-moment 1 4 1 8) (ly:make-moment 1/4 -1/8) (ly:make-moment 0) (ly:make-moment 6 4))
(t (ly:moment? (ly:make-moment 1 4)) (ly:moment? 1/4) (ly:moment-main (ly:make-moment 3 8)) (ly:moment-grace (ly:make-moment 1/4 -1/8)))
(t (ly:moment-main-numerator (ly:make-moment 6 8)) (ly:moment-main-denominator (ly:make-moment 6 8))
   (ly:moment-grace-numerator (ly:make-moment 1 4 3 16)) (ly:moment-grace-denominator (ly:make-moment 1 4 3 16)))
(t (ly:moment-add (ly:make-moment 1 4) (ly:make-moment 1 8)) (ly:moment-sub (ly:make-moment 1 4) (ly:make-moment 1 2))
   (ly:moment-mul (ly:make-moment 1 4) 3) (ly:moment-mul (ly:make-moment 1 4) (ly:make-moment 2 3))
   (ly:moment-div (ly:make-moment 1 4) 3/2) (ly:moment-div (ly:make-moment 1 4) (ly:make-moment 1 8)))
(t (ly:moment<? (ly:make-moment 1 4) (ly:make-moment 1 2)) (ly:moment<? (ly:make-moment 1 2) (ly:make-moment 1 4))
   (ly:moment<? (ly:make-moment 1/4 -1/8) (ly:make-moment 1/4)) (equal? (ly:make-moment 2 8) (ly:make-moment 1 4))
   (eq? (ly:make-moment 1 4) (ly:make-moment 1 4)))
(t (ly:make-moment +inf.0) (ly:make-moment -inf.0) (ly:moment-main (ly:make-moment +inf.0)))
(t (try (lambda () (ly:make-moment 'a))) (try (lambda () (ly:make-moment 0.5))) (try (lambda () (ly:moment-add 1 2))))

;; pitches
(define c (ly:make-pitch 0 0 0))
(define fis (ly:make-pitch 0 3 1/2))
(define bes (ly:make-pitch -1 6 -1/2))
(t c fis bes (ly:make-pitch 1 0) (ly:make-pitch -2 4 1) (ly:make-pitch 0 7 0) (ly:make-pitch 0 -1 0) (ly:make-pitch 0 2 1/4) (ly:make-pitch 0 2 -3/4))
(t (ly:pitch? c) (ly:pitch? 0) (ly:pitch-octave bes) (ly:pitch-notename bes) (ly:pitch-alteration bes) (ly:pitch-steps bes))
(t (ly:pitch-semitones fis) (ly:pitch-semitones bes) (ly:pitch-quartertones fis) (ly:pitch-tones fis) (ly:pitch-tones bes))
(t (ly:pitch-transpose c fis) (ly:pitch-transpose fis fis) (ly:pitch-transpose bes (ly:make-pitch 0 1 0)) (ly:pitch-transpose (ly:make-pitch 0 6 0) (ly:make-pitch 0 1 0)))
(t (ly:pitch-diff fis c) (ly:pitch-diff c fis) (ly:pitch-diff bes fis) (ly:pitch-negate fis) (ly:pitch-negate bes))
(t (ly:pitch<? c fis) (ly:pitch<? fis c) (ly:pitch<? bes c) (equal? (ly:make-pitch 0 3 1/2) fis) (equal? c fis))
(t (ly:pitch-transpose (ly:make-pitch 0 2 1/2) (ly:make-pitch 0 2 1/2)) (ly:pitch-transpose (ly:make-pitch 0 0 -1/2) (ly:make-pitch -1 6 -1/2)))
(t (try (lambda () (ly:make-pitch 0.5 0))) (try (lambda () (ly:make-pitch 0 0 0.5))) (try (lambda () (ly:pitch-octave 'c))))

;; durations
(define quarter (ly:make-duration 2))
(define dotted-eighth (ly:make-duration 3 1))
(define triplet-eighth (ly:make-duration 3 0 2/3))
(t quarter dotted-eighth triplet-eighth (ly:make-duration 0) (ly:make-duration -1) (ly:make-duration -2 1) (ly:make-duration 2 2) (ly:make-duration 2 0 3 2))
(t (ly:duration? quarter) (ly:duration? 4) (ly:duration-log dotted-eighth) (ly:duration-dot-count dotted-eighth)
   (ly:duration-factor triplet-eighth) (ly:duration-scale triplet-eighth))
(t (ly:duration->number quarter) (ly:duration->number dotted-eighth) (ly:duration->number triplet-eighth)
   (ly:duration->moment dotted-eighth) (ly:duration->string triplet-eighth) (ly:duration->string (ly:make-duration 2 2)))
(t (ly:duration<? quarter dotted-eighth) (ly:duration<? dotted-eighth quarter) (equal? quarter (ly:make-duration 2 0)) (equal? quarter dotted-eighth))
(t (ly:duration-compress quarter 2/3) (ly:duration-compress triplet-eighth 3/2) (ly:duration-compress quarter 1))
(t (ly:number->duration 1/4) (ly:number->duration 3/8) (ly:number->duration 1/12) (ly:number->duration 7/16) (ly:number->duration 5/16)
   (ly:number->duration 2) (ly:number->duration 3) (ly:number->duration 1/256) (ly:number->duration 0) (ly:number->duration 5/4))
(t (ly:intlog2 1) (ly:intlog2 2) (ly:intlog2 3) (ly:intlog2 64) (ly:intlog2 1000))

;; property objects
(define p (ly:make-prob 'thing '((a . 1) (b . 2)) 'c 3))
(t (ly:prob? p) (ly:prob? 1) (ly:prob-type? p 'thing) (ly:prob-type? p 'other) (ly:prob-property p 'a) (ly:prob-property p 'c)
   (ly:prob-property p 'missing) (ly:prob-property p 'missing 'default))
(ly:prob-set-property! p 'a 10)
(set! (ly:prob-property p 'd) 4)
(t (ly:prob-property p 'a) (ly:prob-property p 'd) (ly:prob-mutable-properties p) (ly:prob-immutable-properties p))
(t (ly:prob-property? p 'a) (ly:prob-set-property! p 'flag #t) (ly:prob-property? p 'flag))
(t (equal? (ly:make-prob 'x '((a . 1))) (ly:make-prob 'x '((a . 1)))) (equal? (ly:make-prob 'x '((a . 1))) (ly:make-prob 'x '((a . 2)))))

;; music
(define m (ly:make-music (list (cons 'name 'NoteEvent) (cons 'types '(event note-event)) (cons 'pitch fis) (cons 'duration quarter))))
(t (ly:music? m) (ly:music? p) (ly:prob? m) (ly:music-property m 'name) (ly:music-property m 'pitch) (ly:music-property m 'nothing)
   (ly:music-property m 'nothing 'fallback) (ly:music-length m) (ly:music-start m) (ly:music-duration-length m))
(ly:music-set-property! m 'duration dotted-eighth)
(set! (ly:music-property m 'tweak) 'yes)
(t (ly:music-length m) (ly:music-property m 'tweak) (ly:music-mutable-properties m))
(define m2 (ly:music-deep-copy m))
(ly:music-set-property! m2 'tweak 'no)
(t (ly:music-property m 'tweak) (ly:music-property m2 'tweak) (equal? m m2) (equal? m (ly:music-deep-copy m)) (eq? m m2))
(ly:music-set-property! m 'pitch c)
(ly:music-transpose m fis)
(t (ly:music-property m 'pitch) (ly:music-list? (list m m2)) (ly:music-list? (list m 1)) (ly:music-list? '()) (ly:event? m))
(define seq (ly:make-music (list (cons 'name 'SequentialMusic) (cons 'types '(sequential-music)))))
(ly:music-set-property! seq 'elements (list m m2))
(ly:music-transpose seq (ly:make-pitch 0 1 0))
(t (ly:music-property m 'pitch) (ly:music-property m2 'pitch))
(ly:music-duration-compress m (ly:make-moment 2 3))
(t (ly:music-property m 'duration) (ly:music-length m))
(t (ly:transpose-key-alist '((0 . 0) (3 . 1/2) ((1 . 6) . -1/2)) (ly:make-pitch 0 1 0)))

;; stream events
(define ev (ly:make-stream-event '(note-event rhythmic-event music-event StreamEvent) (list (cons 'pitch c))))
(t (ly:stream-event? ev) (ly:stream-event? m) (ly:prob? ev) (ly:event-property ev 'pitch) (ly:event-property ev 'class) (ly:event-property ev 'x 'none))
(ly:event-set-property! ev 'x 5)
(define ev2 (ly:event-deep-copy ev))
(ly:event-set-property! ev2 'x 6)
(t (ly:event-property ev 'x) (ly:event-property ev2 'x))

;; unpure-pure containers
(define upc (ly:make-unpure-pure-container (lambda (grob) (list 'unpure grob)) (lambda (grob start end) (list 'pure grob start end))))
(t (ly:unpure-pure-container? upc) (ly:unpure-pure-container? 1) (ly:unpure-call upc 'g) (ly:pure-call upc 'g 1 2)
   (ly:unpure-call 5 'g) (ly:pure-call 5 'g 1 2) ((ly:unpure-pure-container-unpure-part upc) 'h) ((ly:unpure-pure-container-pure-part upc) 'h 3 4))
(define upc2 (ly:make-unpure-pure-container (lambda (grob . rest) (list 'both grob rest))))
(t (ly:unpure-call upc2 'g) (ly:pure-call upc2 'g 1 2) (ly:pure-call upc2 'g 1 2 'extra) ((ly:unpure-pure-container-pure-part upc2) 'g 1 2 'x))
(t (ly:unpure-pure-container-pure-part (ly:make-unpure-pure-container 7)) (ly:unpure-pure-container-unpure-part (ly:make-unpure-pure-container 7 8)))

;; general helpers
(t (ly:format "~a ~s ~4f ~$ ~~ ~a" 'sym "str\"q" 3.14159265 2.5 12) (ly:format "~a" 1.5) (ly:format "~2f|~0f|~8f" 1.005 2.5 1/3))
(t (ly:number->string 42) (ly:number->string 1.5) (ly:number->string -7) (ly:number->string -0.00004) (ly:number->string 2.00005))
(t (ly:dir? 1) (ly:dir? -1) (ly:dir? 0) (ly:dir? 2) (ly:dir? 'up) (ly:dimension? 1.5) (ly:dimension? 'x))
(t (ly:assoc-get 'b '((a . 1) (b . 2))) (ly:assoc-get 'z '((a . 1))) (ly:assoc-get 'z '((a . 1)) 'dflt) (ly:assoc-get "k" '(("k" . v))))
(t (ly:chain-assoc-get 'b '(((a . 1)) ((b . 2) (a . 3)))) (ly:chain-assoc-get 'a '(((a . 1)) ((b . 2) (a . 3)))) (ly:chain-assoc-get 'z '(((a . 1))) 'dflt)
   (ly:chain-assoc-get 'z '()))
(t (ly:string-substitute "a" "bb" "banana") (ly:string-percent-encode "a b/ç.x~y") (ly:camel-case->lisp-identifier 'NoteHead) (ly:camel-case->lisp-identifier 'Staff_symbol_engraver))
(t (ly:wide-char->utf-8 955) (length (ly:version)) (sort (ly:hash-table-keys (let ((h (make-hash-table))) (hashq-set! h 'x 1) (hashq-set! h 'y 2) h)) (lambda (a b) (string<? (symbol->string a) (symbol->string b)))))
