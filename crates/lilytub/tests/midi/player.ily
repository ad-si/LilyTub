\version "2.26.0"

%% A "player" for testing performers without the music iterators.
%%
%% `\player MUSIC` flattens MUSIC into a schedule of stream events and
%% property settings, and returns a single skip of the same length that
%% carries the schedule.  The Scheme performer `Player`, which has to be
%% in the Score context, plays the schedule: at each of its moments it
%% broadcasts the events in the contexts they belong to.
%%
%% The top-level skip is iterated by Event_iterator, the only kind of
%% iterator this needs; its bottom context (the first Staff and Voice, or
%% whatever the default children of the Score are) is the only one that
%% lives as long as the score.  All music outside of `\new` is played
%% there.  A context made with `\new` is created by the player when it
%% is needed, and removed again at the end of the time step, as nothing
%% holds on to it.
%%
%% The result is not what the real iterators would do in every detail,
%% but it is the same in LilyPond and in LilyTub.

#(define (player-voice-level? type)
   (memq type '(Voice DrumVoice CueVoice NullVoice TabVoice)))

%% Music::to_event
#(define (player-music->event m)
   (let* ((class (ly:camel-case->lisp-identifier (ly:music-property m 'name)))
          (e (ly:make-stream-event (ly:make-event-class class)
                                   (ly:music-mutable-properties m)))
          (len (ly:music-length m))
          (arts (ly:event-property e 'articulations)))
     (if (not (equal? len (ly:make-moment 0)))
         (ly:event-set-property! e 'length len))
     (if (pair? arts)
         (ly:event-set-property! e 'articulations (map player-music->event arts)))
     (ly:event-set-property! e 'music-cause m)
     e))

%% Rhythmic_music_iterator::process
#(define (player-report-rhythmic context m)
   (let* ((source (ly:context-event-source context))
          (e (player-music->event m))
          (arts (ly:event-property e 'articulations)))
     (if (pair? arts)
         (let ((listened?
                (lambda (art)
                  (ly:listened-event-class? source (ly:event-property art 'class)))))
           (ly:event-set-property! e 'articulations
                                   (filter (lambda (art) (not (listened? art))) arts))
           (ly:broadcast source e)
           (for-each (lambda (art) (ly:broadcast source art))
                     (filter listened? arts)))
         (ly:broadcast source e))))

#(define (player-elements m)
   (let ((callback (ly:music-property m 'elements-callback)))
     (if (procedure? callback)
         (callback m)
         (ly:music-property m 'elements))))

%% The context that music inside a context specification is played in:
%% score, staff, bottom (the long-lived contexts), or a list of
%% (type id operations key) for contexts created on demand.
#(define player-context-count 0)
#(define (player-specified-context m ctx)
   (let* ((type (ly:music-property m 'context-type))
          (id (ly:music-property m 'context-id))
          (path (if (pair? ctx) ctx '())))
     (cond
      ((memq type '(Score Timing)) 'score)
      ((eq? #t (ly:music-property m 'create-new))
       (set! player-context-count (1+ player-context-count))
       (append (if (player-voice-level? type)
                   (filter (lambda (elt) (not (player-voice-level? (car elt)))) path)
                   '())
               (list (list type
                           (if (string? id) id "")
                           (ly:music-property m 'property-operations)
                           player-context-count))))
      ((pair? ctx)
       (let ((tail (find-tail (lambda (elt) (eq? (car elt) type)) (reverse ctx))))
         (if tail (reverse tail) ctx)))
      ((eq? type 'Staff) 'staff)
      (else 'bottom))))

%% Times are pairs (main . grace).
#(define (player-advance now len grace?)
   (let ((main (ly:moment-main len)))
     (if grace?
         (cons (car now) (+ (cdr now) main))
         (cons (+ (car now) main) (cdr now)))))

#(define (player-walk m ctx now grace? emit)
   (define (type? t) (music-is-of-type? m t))
   (define (sequence elements)
     (fold (lambda (e t) (player-walk e ctx t grace? emit)) now elements))
   (let ((name (ly:music-property m 'name))
         (element (ly:music-property m 'element)))
     (cond
      ((type? 'context-specification)
       (player-walk element (player-specified-context m ctx) now grace? emit))
      ;; Only creates the contexts that its music needs.
      ((type? 'initial-context-music) now)
      ((type? 'grace-music)
       (let ((len (ly:moment-main (ly:music-length element))))
         (player-walk element ctx (cons (car now) (- len)) #t emit)
         now))
      ((type? 'event-chord)
       (for-each (lambda (e) (emit now ctx 'event e)) (ly:music-property m 'elements))
       (player-advance now (ly:music-length m) grace?))
      ((type? 'simultaneous-music)
       (fold (lambda (e latest)
               (let ((end (player-walk e ctx now grace? emit)))
                 (if (or (> (car end) (car latest))
                         (and (= (car end) (car latest)) (> (cdr end) (cdr latest))))
                     end
                     latest)))
             now
             (player-elements m)))
      ((type? 'rhythmic-event)
       (emit now ctx 'rhythmic m)
       (player-advance now (ly:music-length m) grace?))
      ((type? 'event)
       (if (not (type? 'skip-event))
           (emit now ctx 'event m))
       (player-advance now (ly:music-length m) grace?))
      ((eq? name 'PropertySet) (emit now ctx 'set m) now)
      ((eq? name 'PropertyUnset) (emit now ctx 'unset m) now)
      ((eq? name 'ApplyContext) (emit now ctx 'apply m) now)
      ((procedure? (ly:music-property m 'elements-callback))
       (sequence (player-elements m)))
      ((ly:music? element)
       (player-walk element ctx now grace? emit))
      ((pair? (ly:music-property m 'elements))
       (sequence (ly:music-property m 'elements)))
      (else now))))

player =
#(define-music-function (music) (ly:music?)
   (let* ((actions '())
          (count 0)
          (emit (lambda (now ctx kind m)
                  (set! actions
                        (cons (list (ly:make-moment (car now) (cdr now)) count ctx kind m)
                              actions))
                  (set! count (1+ count))))
          (end (player-walk music 'bottom (cons 0 0) #f emit))
          (schedule (stable-sort (reverse actions)
                                 (lambda (a b) (ly:moment<? (car a) (car b))))))
     (make-music 'SkipEvent
                 'iterator-ctor '()
                 'length (ly:make-moment (car end))
                 'procedure (lambda () schedule))))

#(define (Player context)
   (let ((pending '())
         (created '())
         (staff #f)
         (bottom #f))

     (define (create! parent elt)
       (ly:broadcast (ly:context-event-source parent)
                     (ly:make-stream-event
                      (ly:make-event-class 'CreateContext)
                      `((ops . ,(caddr elt))
                        (type . ,(car elt))
                        (id . ,(cadr elt)))))
       (let ((new (last (ly:context-children parent))))
         (set! created (acons (cadddr elt) new created))
         new))

     (define (resolve spec)
       (case spec
         ((score) context)
         ((staff) staff)
         ((bottom) bottom)
         (else
          (let loop ((parent #f) (path spec))
            (if (null? path)
                parent
                (let* ((elt (car path))
                       (parent (or parent
                                   (if (player-voice-level? (car elt)) staff context)))
                       (found (assv (cadddr elt) created)))
                  (loop (if found (cdr found) (create! parent elt))
                        (cdr path))))))))

     (define (property-event class m with-value?)
       (let ((origin (ly:music-property m 'origin)))
         (ly:make-stream-event
          (ly:make-event-class class)
          (append
           (list (cons 'symbol (ly:music-property m 'symbol)))
           (if with-value? (list (cons 'value (ly:music-property m 'value))) '())
           (if (null? origin) '() (list (cons 'origin origin)))))))

     (define (perform! action)
       (let* ((c (resolve (caddr action)))
              (m (list-ref action 4))
              (source (ly:context-event-source c)))
         (case (cadddr action)
           ((event) (ly:broadcast source (player-music->event m)))
           ((rhythmic) (player-report-rhythmic c m))
           ((set) (ly:broadcast source (property-event 'SetProperty m #t)))
           ((unset) (ly:broadcast source (property-event 'UnsetProperty m #f)))
           ((apply) ((ly:music-property m 'procedure) c)))))

     (define (run)
       (let ((now (ly:context-current-moment context)))
         ;; The contexts created in the previous time step are gone.
         (set! created '())
         (let loop ()
           (if (and (pair? pending)
                    (not (ly:moment<? now (car (car pending)))))
               (let ((action (car pending)))
                 (set! pending (cdr pending))
                 (perform! action)
                 (loop))))))

     (make-performer
      (listeners
       ((skip-event performer event)
        (let ((schedule (ly:event-property event 'procedure)))
          (if (procedure? schedule)
              (let ((now (ly:context-current-moment context)))
                (set! pending (schedule))
                (set! staff (car (ly:context-children context)))
                (set! bottom (if (pair? (ly:context-children staff))
                                 (car (ly:context-children staff))
                                 staff))
                (for-each (lambda (action)
                            (if (ly:moment<? now (car action))
                                (ly:context-schedule-moment context (car action))))
                          pending)
                (run))))))
      ((start-translation-timestep performer)
       (run)))))
