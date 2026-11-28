%% Runs music through contexts stripped down to chosen engravers, without
%% any typesetting, and prints what they do: the grobs they announce, in
%% order, and at the end the state of every grob.
%%
%% Engravers written in Scheme stand in for what is not under test:
%% - `recorder' prints announcements and gives every grob a Y parent (in
%%   place of the system's Axis_group_interface::add_element);
%% - `columns' makes the paper columns of each time step (in place of
%%   Paper_column_engraver);
%% - `tracer' prints context properties at the end of each time step;
%% - the `...-maker' engravers create grobs that the engravers under test
%%   react to.

#(define recorded '())

#(define (ref x)
  (cond ((ly:grob? x)
         (let ((entry (assq x recorded)))
           (if entry
               (format #f "#~a:~a" (cadr entry) (cddr entry))
               (format #f "~a" (grob::name x)))))
        (else x)))

#(define (show v)
  (cond ((ly:grob? v) (ref v))
        ((ly:stream-event? v) (format #f "<~a>" (car (ly:event-property v 'class))))
        ((ly:grob-array? v) (map show (ly:grob-array->list v)))
        ((ly:moment? v) (format #f "~a/~a" (ly:moment-main v) (ly:moment-grace v)))
        ((ly:context? v) (format #f "<~a>" (ly:context-name v)))
        ((procedure? v) "<procedure>")
        ((ly:pitch? v) (format #f "<pitch ~a>" (ly:pitch-steps v)))
        ((pair? v) (cons (show (car v)) (show (cdr v))))
        ((and (number? v) (inexact? v) (not (inf? v)) (not (nan? v))) (/ (round (* v 1e6)) 1e6))
        (else v)))

#(define (recorder context)
  `((acknowledgers
     . ((grob-interface
         . ,(lambda (engraver grob source)
              (if (not (assq grob recorded))
                  (set! recorded (cons (cons grob (cons (length recorded) (grob::name grob))) recorded)))
              (format #t "  announce ~a from ~a\n" (ref grob) source)
              (if (not (ly:grob? (ly:grob-parent grob Y)))
                  (ly:grob-set-parent! grob Y (ly:context-property context 'rootSystem)))))))
    (end-acknowledgers
     . ((grob-interface
         . ,(lambda (engraver grob source)
              (format #t "  end ~a from ~a\n" (ref grob) source)))))
    (stop-translation-timestep
     . ,(lambda (engraver)
          (format #t " step ~a\n" (show (ly:context-current-moment context)))))))

%% WHICH names the columns to make: `command', `musical'.  Like
%% Paper_column_engraver, this makes the first columns when the engraver
%% is initialised: a Score context comes into being during its first time
%% step, too late for start-translation-timestep.
#(define (columns . which)
  (lambda (context)
    (let ((make-columns
           (lambda (engraver)
             (ly:context-set-property! context 'forbidBreak #f)
             (if (memq 'command which)
                 (ly:context-set-property! context 'currentCommandColumn
                                           (ly:engraver-make-grob engraver 'NonMusicalPaperColumn '())))
             (if (memq 'musical which)
                 (ly:context-set-property! context 'currentMusicalColumn
                                           (ly:engraver-make-grob engraver 'PaperColumn '()))))))
      `((initialize . ,make-columns)
        (start-translation-timestep . ,make-columns)))))

#(define (tracer . props)
  (lambda (context)
    `((stop-translation-timestep
       . ,(lambda (engraver)
            (for-each
             (lambda (prop)
               (format #t "  ~a.~a = ~s\n" (ly:context-name context) prop (show (ly:context-property context prop))))
             props))))))

%% Makes a grob GROB-NAME for every event of EVENT-CLASS.
#(define (event-maker event-class grob-name)
  (lambda (context)
    (let ((evs '()))
      `((listeners . ((,event-class . ,(lambda (engraver event) (set! evs (cons event evs))))))
        (process-music
         . ,(lambda (engraver)
              (for-each (lambda (ev) (ly:engraver-make-grob engraver grob-name ev)) (reverse evs))
              (set! evs '())))))))

%% Makes a spanner GROB-NAME from the start event to the stop event of
%% EVENT-CLASS.
#(define (span-maker event-class grob-name)
  (lambda (context)
    (let ((evs '()) (span #f))
      `((listeners . ((,event-class . ,(lambda (engraver event) (set! evs (cons event evs))))))
        (process-music
         . ,(lambda (engraver)
              (for-each
               (lambda (ev)
                 (if (eqv? (ly:event-property ev 'span-direction) START)
                     (set! span (ly:engraver-make-grob engraver grob-name ev))
                     (begin
                       (ly:engraver-announce-end-grob engraver span ev)
                       (set! span #f))))
               (reverse evs))
              (set! evs '())))))))

%% Makes one grob GROB-NAME in the first time step.
#(define (once-maker grob-name)
  (lambda (context)
    (let ((done #f))
      `((process-music
         . ,(lambda (engraver)
              (if (not done)
                  (begin
                    (set! done #t)
                    (ly:engraver-make-grob engraver grob-name '())))))))))

#(define (strip! layout name keep)
  (let* ((def (ly:output-def-lookup layout name))
         (old (ly:context-def-lookup def 'consists))
         (mods (append (map (lambda (tr) `(remove ,tr)) old)
                       (map (lambda (tr) `(consists ,tr)) keep))))
    (ly:output-def-set-variable! layout name (ly:context-def-modify def (ly:make-context-mod mods)))))

#(define (dump-grob entry properties objects)
  (let* ((g (car entry))
         (live (pair? (ly:grob-property-data g 'meta))))
    (format #t " #~a:~a~a" (cadr entry) (cddr entry) (if live "" " (dead)"))
    (if live
        (begin
          (format #t " cause=~s" (show (ly:grob-property-data g 'cause)))
          (if (ly:spanner? g)
              (format #t " bounds=~s" (cons (show (ly:spanner-bound g LEFT)) (show (ly:spanner-bound g RIGHT)))))
          (format #t " parents=~s" (cons (show (ly:grob-parent g X)) (show (ly:grob-parent g Y))))
          (for-each
           (lambda (p)
             (let ((v (ly:grob-property-data g p)))
               (if (not (null? v)) (format #t " ~a=~s" p (show v)))))
           properties)
          (for-each
           (lambda (o)
             (let ((v (ly:grob-object g o)))
               (if (not (null? v)) (format #t " ~a=>~s" o (show v)))))
           objects)))
    (newline)))

%% CONTEXTS is an alist from context names to translators: names of
%% engravers, or Scheme engravers.  All other translators are removed
%% from all contexts.  PROPERTIES and OBJECTS are the grob properties and
%% objects to print for every grob at the end.
runEngravers =
#(define-void-function (label layout contexts properties objects music)
   (string? ly:output-def? list? list? list? ly:music?)
   (let ((layout (ly:output-def-clone layout)))
     (set! recorded '())
     (format #t "~a\n" label)
     (for-each
      (lambda (entry)
        (let ((name (car entry)))
          (strip! layout name
                  (append (or (assq-ref contexts name) '())
                          (if (eq? name 'Score) (list recorder) '())))))
      (ly:output-find-context-def layout))
     (ly:run-translator music layout)
     (format #t " grobs\n")
     (for-each (lambda (entry) (dump-grob entry properties objects)) (reverse recorded))
     (newline)
     (force-output)))

%% Stands in for Axis_group_engraver: makes a VerticalAxisGroup in the
%% first time step, and makes it the Y parent of the grobs of its context.
#(define (axis-grouper context)
  (let ((group #f))
    `((process-music
       . ,(lambda (engraver)
            (if (not group)
                (set! group (ly:engraver-make-grob engraver 'VerticalAxisGroup '())))))
      (acknowledgers
       . ((grob-interface
           . ,(lambda (engraver grob source)
                (if (and group (not (ly:grob? (ly:grob-parent grob Y))))
                    (ly:grob-set-parent! grob Y group)))))))))

%% Stands in for a top-level Vertical_align_engraver: collects the axis
%% groups in a VerticalAlignment, without Align_interface::add_element.
#(define (aligner context)
  (let ((alignment #f))
    `((acknowledgers
       . ((hara-kiri-group-spanner-interface
           . ,(lambda (engraver grob source)
                (if (not alignment)
                    (set! alignment (ly:engraver-make-grob engraver 'VerticalAlignment '())))
                (ly:pointer-group-interface::add-grob alignment 'elements grob)
                (ly:grob-set-parent! grob Y alignment))))))))
