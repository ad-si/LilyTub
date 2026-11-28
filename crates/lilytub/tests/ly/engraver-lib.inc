;;; Shared by the engraver tests (loaded with `load`, not a test itself).
;;;
;;; An engraver is observed in a score whose contexts consist of nothing
;;; but the engravers under test: the layout functions most engravers'
;;; neighbours need are not ported yet.  What the engravers do is recorded
;;; by a Scheme engraver in the Score context.

;; LilyTub's --lilytub-load evaluates a program without parsing init.ly.
(if (not (defined? '$defaultlayout))
    (begin (ly:parse-init "declarations-init.ly") (session-replay)))

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))

(define (symbol<? a b) (string<? (symbol->string a) (symbol->string b)))

(define (translator-creator name)
  (find (lambda (tr) (eq? (ly:translator-name tr) name)) (ly:get-all-translators)))

;; The description of a translator class, in a stable order.
(define (translator-summary name)
  (let* ((desc (ly:translator-description (translator-creator name)))
         (sorted (lambda (key) (sort (assq-ref desc key) symbol<?))))
    (list name
          (assq-ref desc 'description)
          (cons 'grobs-created (sorted 'grobs-created))
          (cons 'events-accepted (sorted 'events-accepted))
          (cons 'properties-read (sorted 'properties-read))
          (cons 'properties-written (sorted 'properties-written)))))

;; A printable stand-in for a value of a grob or context property.
(define (show v)
  (cond ((ly:grob? v) (list 'grob (grob::name v)))
        ((ly:grob-array? v) (cons 'grobs (map grob::name (ly:grob-array->list v))))
        ((ly:stream-event? v) (list 'event (car (ly:event-property v 'class))))
        ((ly:music? v) (list 'music (ly:music-property v 'name)))
        ((ly:context? v) (list 'context (ly:context-name v)))
        ((ly:moment? v) (list 'moment (ly:moment-main v) (ly:moment-grace v)))
        ((ly:pitch? v) (list 'pitch (ly:pitch-octave v) (ly:pitch-notename v) (ly:pitch-alteration v)))
        ((ly:duration? v) (list 'duration (ly:duration-log v) (ly:duration-dot-count v) (ly:duration-scale v)))
        ((procedure? v) 'procedure)
        ((ly:unpure-pure-container? v) 'unpure-pure-container)
        ((pair? v) (cons (show (car v)) (show (cdr v))))
        ((and (number? v) (inexact? v)) (rounded v))
        (else v)))

;; A layout whose context definitions consist only of the translators in
;; `keep` (an alist from context name to translator names or procedures),
;; e.g. '((Score Timing_translator) (Staff Clef_engraver) (Voice)).
(define (bare-layout keep)
  (let ((layout (ly:output-def-clone $defaultlayout)))
    (for-each
     (lambda (entry)
       (let* ((name (car entry))
              (def (cdr entry))
              (present (ly:context-def-lookup def 'consists))
              (wanted (or (assq-ref keep name) '()))
              (mods (append (map (lambda (tr) (list 'remove tr)) present)
                            (map (lambda (tr) (list 'consists tr)) wanted))))
         (ly:output-def-set-variable! layout name (ly:context-def-modify def (ly:make-context-mod mods)))))
     (ly:output-find-context-def layout))
    layout))

;; Stands in for Paper_column_engraver: one musical and one non-musical
;; column per time step, known to the contexts as usual.  The columns get
;; the system as parent at once (see recording-engraver).
(define (column-engraver context)
  (let* ((make-column
          (lambda (engraver name)
            (let ((column (ly:engraver-make-grob engraver name '()))
                  (system (ly:context-property context 'rootSystem)))
              (ly:grob-set-parent! column X system)
              (ly:grob-set-parent! column Y system)
              column)))
         (make-columns
          (lambda (engraver)
            (ly:context-set-property! context 'currentCommandColumn (make-column engraver 'NonMusicalPaperColumn))
            (ly:context-set-property! context 'currentMusicalColumn (make-column engraver 'PaperColumn)))))
    (make-engraver
     ((initialize engraver) (make-columns engraver))
     ((stop-translation-timestep engraver) (make-columns engraver)))))

;; Makes an engraver that calls (report tag grob source-engraver) for every
;; grob announced (tag `new') or ended (tag `end') in its context or below,
;; and (report 'step grob #f) for every grob announced in a time step when
;; the step is over (and when the score ends, for the grobs made then).
;; Must be the last translator of the Score context.
;;
;; At the end of a time step the score engraver adds the grobs without
;; vertical parent to the system (Axis_group_interface::add_element).  That
;; is layout code; to keep it out of the picture such grobs get the system as
;; parent here, without becoming its elements.
(define (recording-engraver report)
  (lambda (context)
    (let* ((grobs '())
           (flush (lambda ()
                    (for-each
                     (lambda (grob)
                       (report 'step grob #f)
                       (if (not (ly:grob? (ly:grob-parent grob Y #f)))
                           (ly:grob-set-parent! grob Y (ly:context-property context 'rootSystem))))
                     (reverse grobs))
                    (set! grobs '()))))
      (make-engraver
       (acknowledgers
        ((grob-interface engraver grob source)
         (set! grobs (cons grob grobs))
         (report 'new grob source)))
       (end-acknowledgers
        ((grob-interface engraver grob source) (report 'end grob source)))
       ((stop-translation-timestep engraver) (flush))
       ((finalize engraver) (flush))))))

;; Interprets `music` with the layout and returns the global context.
;; This is ly:run-translator without its progress message.
(define (run-engravers layout music)
  (let ((global (ly:make-global-context layout)))
    (ly:make-global-translator global)
    (ly:interpret-music-expression music global)
    global))

;; How a translator object prints, e.g. "#<Translator Clef_engraver >".
(define (translator-string tr) (format #f "~a" tr))
