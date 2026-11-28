// Stand-in for lily/include/lily-guile.hh: just enough of Scheme for the
// beat structure, a list of unsigned numbers.
#ifndef LILY_GUILE_HH
#define LILY_GUILE_HH

#include "direction.hh"
#include "flower-proto.hh"
#include "rational.hh"
#include "warn.hh"

#include <string>

struct Scm_node
{
  unsigned value;
  Scm_node *car;
  Scm_node *cdr;
};

typedef Scm_node *SCM;

#define SCM_EOL nullptr

inline bool
scm_is_null (SCM s)
{
  return !s;
}

inline SCM
scm_car (SCM s)
{
  return s->car;
}

inline SCM
scm_cdr (SCM s)
{
  return s->cdr;
}

inline void
scm_gc_mark (SCM)
{
}

template <class T>
T from_scm (SCM s);

template <>
inline unsigned
from_scm<unsigned> (SCM s)
{
  return s->value;
}

#endif /* LILY_GUILE_HH */
