// Stand-in for lily/include/lily-guile.hh, lily/include/grob.hh and the
// headers of the grob interfaces: just enough of Scheme and of grobs for
// the parts of Beam_scoring_problem that the harness runs.  A grob is a
// table of properties; a Scheme value is a number, a boolean, a pair of
// numbers, a string, or unset.
#ifndef LILY_GUILE_HH
#define LILY_GUILE_HH

#include "direction.hh"
#include "drul-array.hh"
#include "flower-proto.hh"
#include "interval.hh"
#include "lily-proto.hh"
#include "real.hh"
#include "warn.hh"

#include <cstdio>
#include <map>
#include <string>

struct Scm_obj
{
  enum Kind
  {
    NUMBER,
    BOOLEAN,
    PAIR,
    STRING
  };
  Kind kind;
  double number;
  bool boolean;
  double car;
  double cdr;
  std::string string;
};

// A null pointer is the empty list, i.e. an unset property.
typedef Scm_obj const *SCM;

#define SCM_EOL nullptr

inline SCM
make_number (double x)
{
  return new Scm_obj {Scm_obj::NUMBER, x, false, 0, 0, ""};
}

inline SCM
make_boolean (bool b)
{
  return new Scm_obj {Scm_obj::BOOLEAN, 0, b, 0, 0, ""};
}

inline SCM
make_pair (double car, double cdr)
{
  return new Scm_obj {Scm_obj::PAIR, 0, false, car, cdr, ""};
}

inline bool
scm_is_number (SCM s)
{
  return s && s->kind == Scm_obj::NUMBER;
}

inline bool
scm_is_pair (SCM s)
{
  return s && s->kind == Scm_obj::PAIR;
}

inline SCM
to_scm (double x)
{
  return make_number (x);
}

inline SCM
to_scm (const std::string &s)
{
  return new Scm_obj {Scm_obj::STRING, 0, false, 0, 0, s};
}

template <class T>
T from_scm (SCM s);

template <>
inline double
from_scm<double> (SCM s)
{
  return s->number;
}

template <>
inline bool
from_scm<bool> (SCM s)
{
  return s && s->kind == Scm_obj::BOOLEAN && s->boolean;
}

template <>
inline Drul_array<Real>
from_scm<Drul_array<Real>> (SCM s)
{
  return {s->car, s->cdr};
}

inline Interval
from_scm (SCM s, Interval fallback)
{
  return scm_is_pair (s) ? Interval (s->car, s->cdr) : fallback;
}

inline const char *
ly_symbol2scm (const char *name)
{
  return name;
}

class Output_def
{
public:
  std::map<std::string, SCM> variables_;

  SCM lookup_variable (const char *name)
  {
    auto it = variables_.find (name);
    return it == variables_.end () ? nullptr : it->second;
  }
};

class Grob
{
public:
  std::map<std::string, SCM> properties_;
  Output_def *layout_ = nullptr;

  Output_def *layout () const { return layout_; }

  // Messages go to stderr: the Rust tests cannot observe them.
  void programming_error (const std::string &s) const { fprintf (stderr, "programming error: %s\n", s.c_str ()); }
  void warning (const std::string &s) const { fprintf (stderr, "warning: %s\n", s.c_str ()); }
};

class Spanner : public Grob
{
};

inline SCM
get_property (Grob *g, const char *name)
{
  auto it = g->properties_.find (name);
  return it == g->properties_.end () ? nullptr : it->second;
}

inline void
set_property (Grob *g, const char *name, SCM value)
{
  g->properties_[name] = value;
}

inline Direction
get_grob_direction (Grob *g)
{
  SCM d = get_property (g, "direction");
  return scm_is_number (d) ? Direction (static_cast<int> (d->number)) : CENTER;
}

// A beam without a staff symbol: the staff space is 1, and the staff
// line thickness is the `line-thickness' of the layout.
struct Staff_symbol_referencer
{
  static Real staff_space (Grob *) { return 1.0; }
  static Real line_thickness (Grob *me) { return from_scm<double> (me->layout ()->lookup_variable ("line-thickness")); }
};

std::string _ (char const *ch);

#endif /* LILY_GUILE_HH */
