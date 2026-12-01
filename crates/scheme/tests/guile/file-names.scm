;; dirname and basename, on names that mean the same on every platform
;; (not "//", which starts a network name on Windows).
(for-each
 (lambda (f)
   (write (list f (dirname f) (basename f) (basename f ".ly")))
   (newline))
 '("/" "///" "a" "a/" "a/b" "a/b/" "a//b" "/a" "/a/" "///a" "" "x.ly" ".ly" "/d/x.ly" "d/x.ly/"))
