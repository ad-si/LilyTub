// Stand-ins for Guile and for the grob classes, so that upstream's
// simple-spacer.cc and constrained-breaking.cc compile as they are and
// can be driven with hand-made scores.  See ../breaking.cc.
#ifndef FAKE_LILY_HH
#define FAKE_LILY_HH

#include "lily-proto.hh"

#include "axis.hh"
#include "column-x-positions.hh"
#include "direction.hh"
#include "interval.hh"
#include "real.hh"
#include "warn.hh"

#include <cassert>
#include <cstdio>
#include <map>
#include <string>
#include <vector>

class Spring;

// ---- Scheme values ----

struct Cell
{
  enum Kind { NIL, FALSE_, TRUE_, UNDEFINED_, PAIR, REAL, SYMBOL, COLUMN };
  Kind kind;
  double num;
  Cell *car;
  Cell *cdr;
  Paper_column *col;
  const char *name;
};

typedef Cell *SCM;

extern Cell scm_eol_cell, scm_false_cell, scm_true_cell, scm_undefined_cell;
#define SCM_EOL (&scm_eol_cell)
#define SCM_BOOL_F (&scm_false_cell)
#define SCM_BOOL_T (&scm_true_cell)
#define SCM_UNDEFINED (&scm_undefined_cell)

SCM ly_symbol2scm (const char *name);
SCM scm_cons (SCM car, SCM cdr);
SCM to_scm (double x);

inline bool scm_is_eq (SCM a, SCM b) { return a == b; }
inline bool scm_is_pair (SCM s) { return s->kind == Cell::PAIR; }
inline bool scm_is_bool (SCM s) { return s->kind == Cell::FALSE_ || s->kind == Cell::TRUE_; }
inline bool scm_is_number (SCM s) { return s->kind == Cell::REAL; }
inline bool scm_is_symbol (SCM s) { return s->kind == Cell::SYMBOL; }
inline SCM scm_car (SCM s) { assert (scm_is_pair (s)); return s->car; }
inline SCM scm_cdr (SCM s) { assert (scm_is_pair (s)); return s->cdr; }
inline SCM scm_caar (SCM s) { return scm_car (scm_car (s)); }
inline SCM scm_cdar (SCM s) { return scm_cdr (scm_car (s)); }
inline SCM scm_caddar (SCM s) { return scm_car (scm_cdr (scm_cdr (scm_car (s)))); }

inline SCM
scm_sloppy_assq (SCM key, SCM alist)
{
  for (; scm_is_pair (alist); alist = alist->cdr)
    if (scm_is_pair (alist->car) && alist->car->car == key)
      return alist->car;
  return SCM_BOOL_F;
}

template <class T>
T from_scm (SCM s);

template <>
inline bool
from_scm<bool> (SCM s)
{
  return s == SCM_BOOL_T;
}

template <>
inline double
from_scm<double> (SCM s)
{
  assert (s->kind == Cell::REAL);
  return s->num;
}

template <class T, class F>
inline T
from_scm (SCM s, F fallback)
{
  return s->kind == Cell::REAL ? static_cast<T> (s->num) : static_cast<T> (fallback);
}

// ---- smobs ----

template <class T>
class Simple_smob
{
};

#define DECLARE_SCHEME_CALLBACK(NAME, ARGS)

// ---- grobs ----

class Grob
{
public:
  virtual ~Grob () {}
  std::map<std::string, SCM> props_;
  std::map<std::string, SCM> objects_;
};

inline SCM
get_property (Grob *g, const char *name)
{
  auto it = g->props_.find (name);
  return it == g->props_.end () ? SCM_EOL : it->second;
}

inline SCM
get_object (Grob *g, const char *name)
{
  auto it = g->objects_.find (name);
  return it == g->objects_.end () ? SCM_EOL : it->second;
}

class Item : public Grob
{
};

class Paper_column : public Item
{
public:
  vsize rank_ = 0;
  // 0: the column itself, 1: its piece for the end of a line, 2: its
  // piece for the start of a line.
  int kind_ = 0;
  Paper_column *pieces_[2] = {nullptr, nullptr};
  Interval x_extent_;
  Cell self_;

  Paper_column ()
  {
    self_.kind = Cell::COLUMN;
    self_.col = this;
  }

  SCM self_scm () { return &self_; }
  vsize get_rank () const { return rank_; }
  Paper_column *find_prebroken_piece (Direction d)
  {
    return d == LEFT ? pieces_[0] : (d == RIGHT ? pieces_[1] : this);
  }
  Interval extent (Grob *, Axis) { return x_extent_; }

  static bool rank_less (Paper_column *const &a, Paper_column *const &b)
  {
    return a->get_rank () < b->get_rank ();
  }
  static bool is_breakable (Grob *me)
  {
    return scm_is_symbol (get_property (me, "line-break-permission"));
  }
};

template <class T>
T *unsmob (SCM s);

template <>
inline Paper_column *
unsmob<Paper_column> (SCM s)
{
  return s->kind == Cell::COLUMN ? s->col : nullptr;
}

struct Spaceable_grob
{
  static Spring get_spring (Paper_column *me, Grob *other);
  static SCM get_minimum_distances (Grob *me)
  {
    return get_object (me, "minimum-distances");
  }
};

class System
{
public:
  std::vector<Paper_column *> columns_;

  std::vector<Paper_column *> used_columns () { return columns_; }
  // A system without staves has no height.
  Interval begin_of_line_pure_height (vsize, vsize) { return Interval (); }
  Interval rest_of_line_pure_height (vsize, vsize) { return Interval (); }
  Interval pure_refpoint_extent (vsize, vsize) { return Interval (); }
  std::vector<Real> get_footnote_heights_in_range (vsize, vsize) { return {}; }
  std::vector<Real> get_in_note_heights_in_range (vsize, vsize) { return {}; }
};

class Output_def
{
public:
  std::map<std::string, SCM> variables_;

  SCM c_variable (const std::string &name)
  {
    auto it = variables_.find (name);
    return it == variables_.end () ? SCM_UNDEFINED : it->second;
  }
  Real get_dimension (const char *name)
  {
    SCM v = c_variable (name);
    return v->kind == Cell::REAL ? v->num : 0.0;
  }
};

// lily/output-def.cc
inline Interval
line_dimension_interval (Output_def *def, vsize n)
{
  Real lw = def->get_dimension ("line-width");
  Real ind = n ? def->get_dimension ("short-indent") : def->get_dimension ("indent");
  return Interval (ind, lw);
}

class Paper_score
{
public:
  Output_def *layout_ = nullptr;
  System *system_ = nullptr;

  Output_def *layout () { return layout_; }
  System *root_system () { return system_; }
  // lily/paper-score.cc: find_break_indices
  std::vector<vsize> get_break_indices ()
  {
    std::vector<Paper_column *> cols = system_->used_columns ();
    std::vector<vsize> break_indices;
    for (vsize i = 0; i < cols.size (); i++)
      {
        Paper_column *it = cols[i];
        if (Paper_column::is_breakable (cols[i]) && (i == 0 || it->find_prebroken_piece (LEFT))
            && (i == cols.size () - 1 || it->find_prebroken_piece (RIGHT)))
          break_indices.push_back (i);
      }
    return break_indices;
  }
};

// lily/page-layout-problem.cc
struct Page_layout_problem
{
  static bool read_spacing_spec (SCM spec, Real *dest, SCM sym)
  {
    SCM pair = scm_sloppy_assq (sym, spec);
    if (scm_is_pair (pair) && scm_is_number (scm_cdr (pair)))
      {
        *dest = from_scm<double> (scm_cdr (pair));
        return true;
      }
    return false;
  }
};

// Only named by the constructor of Line_details for titles and markups,
// which the scenarios do not use.
class Prob
{
};

inline SCM
get_property (Prob *, const char *)
{
  return SCM_EOL;
}

class Stencil
{
public:
  Interval extent (Axis) const { return Interval (); }
  bool is_empty (Axis) const { return true; }
};

template <>
inline const Stencil *
unsmob<const Stencil> (SCM)
{
  return nullptr;
}

#endif /* FAKE_LILY_HH */
