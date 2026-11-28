// Drives upstream's get_line_forces, get_line_configuration and
// Constrained_breaking (lily/simple-spacer.cc, lily/constrained-breaking.cc)
// through pseudo-random scores made of stand-in columns (shim-breaking/).
// See run.sh.
//
//   breaking            print a digest of the results of each scenario
//   breaking full       print the results themselves
//
// The unit test `agrees_with_upstream` in
// crates/lilytub/src/layout/constrained_breaking.rs builds the same scores
// from real grobs and replays exactly these scenarios: any change here
// must be mirrored there.
//
// Numbers are printed as the bit pattern of the double, so that the
// comparison is exact; NaN is printed as "nan" whatever its sign.

#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <utility>
#include <vector>

#include "fake-lily.hh"

#include "column-x-positions.hh"
#include "constrained-breaking.hh"
#include "simple-spacer.hh"
#include "spring.hh"

// ---- the stand-ins that need storage ----

Cell scm_eol_cell = {Cell::NIL, 0, nullptr, nullptr, nullptr, nullptr};
Cell scm_false_cell = {Cell::FALSE_, 0, nullptr, nullptr, nullptr, nullptr};
Cell scm_true_cell = {Cell::TRUE_, 0, nullptr, nullptr, nullptr, nullptr};
Cell scm_undefined_cell = {Cell::UNDEFINED_, 0, nullptr, nullptr, nullptr, nullptr};

SCM
ly_symbol2scm (const char *name)
{
  static std::map<std::string, SCM> symbols;
  auto it = symbols.find (name);
  if (it != symbols.end ())
    return it->second;
  SCM s = new Cell {Cell::SYMBOL, 0, nullptr, nullptr, nullptr, strdup (name)};
  symbols[name] = s;
  return s;
}

SCM
scm_cons (SCM car, SCM cdr)
{
  return new Cell {Cell::PAIR, 0, car, cdr, nullptr, nullptr};
}

SCM
to_scm (double x)
{
  return new Cell {Cell::REAL, x, nullptr, nullptr, nullptr, nullptr};
}

void
programming_error (const std::string &s, const std::string &)
{
  fprintf (stderr, "programming error: %s\n", s.c_str ());
}

void
warning (const std::string &s, const std::string &)
{
  fprintf (stderr, "warning: %s\n", s.c_str ());
}

std::string
_ (char const *ch)
{
  return ch;
}

static std::map<std::pair<Grob *, Grob *>, Spring> springs;

// lily/spaceable-grob.cc
Spring
Spaceable_grob::get_spring (Paper_column *me, Grob *other)
{
  auto it = springs.find (std::make_pair (static_cast<Grob *> (me), other));
  if (it != springs.end ())
    return it->second;
  programming_error ("No spring between column and next one", "");
  return {};
}

// lily/spaceable-grob.cc: Spaceable_grob::add_rod
static void
add_rod (Paper_column *me, Paper_column *p, Real d)
{
  if (d < 0)
    return;

  SCM mins = Spaceable_grob::get_minimum_distances (me);
  for (SCM s = mins; scm_is_pair (s); s = scm_cdr (s))
    {
      SCM dist = scm_car (s);
      if (scm_is_eq (scm_car (dist), p->self_scm ()))
        {
          if (scm_cdr (dist)->num < d)
            dist->cdr = to_scm (d);
          return;
        }
    }

  me->objects_["minimum-distances"] = scm_cons (scm_cons (p->self_scm (), to_scm (d)), mins);
}

// ---- output ----

// The text of the scenario being run.
static std::string out;

static void
put (const char *format, ...)
{
  char buffer[256];
  va_list args;
  va_start (args, format);
  vsnprintf (buffer, sizeof buffer, format, args);
  va_end (args);
  out += buffer;
}

struct Rng
{
  uint64_t s;

  explicit Rng (uint64_t seed)
    : s (seed * 0x9E3779B97F4A7C15ULL + 1)
  {
  }

  uint32_t next ()
  {
    s = s * 6364136223846793005ULL + 1442695040888963407ULL;
    return static_cast<uint32_t> (s >> 33);
  }

  // An integer from 0 up to n - 1.
  uint32_t below (uint32_t n) { return next () % n; }
};

static void
num (double x)
{
  if (std::isnan (x))
    {
      put (" nan");
      return;
    }
  uint64_t bits;
  memcpy (&bits, &x, sizeof bits);
  put (" %016llx", static_cast<unsigned long long> (bits));
}

static void
flag (bool b)
{
  put (" %d", b ? 1 : 0);
}

static int
permission (SCM p)
{
  if (p == SCM_EOL)
    return 0;
  if (p == ly_symbol2scm ("allow"))
    return 1;
  if (p == ly_symbol2scm ("force"))
    return 2;
  return 3;
}

static void
dump (std::vector<Column_x_positions> const &lines)
{
  put ("lines %zu\n", lines.size ());
  for (auto const &line : lines)
    {
      put ("cols");
      for (Paper_column *c : line.cols_)
        put (" %zu/%d", c->get_rank (), c->kind_);
      put (" loose");
      for (Paper_column *c : line.loose_cols_)
        put (" %zu/%d", c->get_rank (), c->kind_);
      put (" config");
      for (Real x : line.config_)
        num (x);
      put (" force");
      num (line.force_);
      flag (line.satisfies_constraints_);
      put ("\n");
    }
}

static void
dump (std::vector<Line_details> const &lines)
{
  put ("details %zu\n", lines.size ());
  for (auto const &d : lines)
    {
      put ("last %zu force", d.last_column_ ? d.last_column_->get_rank () : static_cast<vsize> (99999));
      num (d.force_);
      put (" permissions %d %d %d penalties", permission (d.break_permission_), permission (d.page_permission_),
           permission (d.turn_permission_));
      num (d.break_penalty_);
      num (d.page_penalty_);
      num (d.turn_penalty_);
      put (" spacing");
      num (d.padding_);
      num (d.title_padding_);
      num (d.min_distance_);
      num (d.title_min_distance_);
      num (d.bottom_padding_);
      num (d.space_);
      num (d.title_space_);
      num (d.inverse_hooke_);
      put (" shape");
      num (d.shape_.begin_[LEFT]);
      num (d.shape_.begin_[RIGHT]);
      num (d.shape_.rest_[LEFT]);
      num (d.shape_.rest_[RIGHT]);
      num (d.refpoint_extent_[LEFT]);
      num (d.refpoint_extent_[RIGHT]);
      num (d.tallness_);
      put (" notes %zu %zu flags %d %d %d %d %d %d\n", d.footnote_heights_.size (), d.in_note_heights_.size (), d.title_ ? 1 : 0,
           d.compressed_lines_count_, d.compressed_nontitle_lines_count_, d.last_markup_line_ ? 1 : 0, d.first_markup_line_ ? 1 : 0,
           d.tight_spacing_ ? 1 : 0);
    }
}

// ---- scenarios ----

static Paper_column *
piece (Paper_column *original, int kind)
{
  Paper_column *p = new Paper_column;
  p->rank_ = original->rank_;
  p->kind_ = kind;
  // A clone has the properties of its original, but not its objects.
  p->props_ = original->props_;
  p->x_extent_ = original->x_extent_;
  return p;
}

static SCM
spacing_spec (Rng &r, bool basic, bool minimum, bool padding)
{
  SCM spec = SCM_EOL;
  if (basic)
    spec = scm_cons (scm_cons (ly_symbol2scm ("basic-distance"), to_scm (r.below (100) / 4.0)), spec);
  if (minimum)
    spec = scm_cons (scm_cons (ly_symbol2scm ("minimum-distance"), to_scm (r.below (100) / 4.0)), spec);
  if (padding)
    spec = scm_cons (scm_cons (ly_symbol2scm ("padding"), to_scm (r.below (100) / 4.0)), spec);
  return spec;
}

static void
breaking_scenario (int seed)
{
  Rng r (seed);
  springs.clear ();

  SCM allow = ly_symbol2scm ("allow");
  SCM force = ly_symbol2scm ("force");

  // Columns come in pairs, as upstream makes them: a non-musical column
  // with an even rank and a musical one with an odd rank; the score ends
  // with a non-musical column.
  vsize bars = 1 + r.below (6);
  vsize n = 2 * bars + 1;
  std::vector<Paper_column *> cols;
  std::vector<bool> loose (n, false);
  for (vsize i = 0; i < n; i++)
    {
      Paper_column *c = new Paper_column;
      c->rank_ = i;
      cols.push_back (c);
      if (i % 2 != 0)
        continue;

      SCM perm = allow;
      if (i != 0 && i != n - 1)
        {
          uint32_t pick = r.below (8);
          if (pick == 0)
            {
              perm = SCM_EOL;
              loose[i] = r.below (2) == 1;
            }
          else if (pick == 1)
            perm = force;
        }
      c->props_["line-break-permission"] = perm;
      if (r.below (4) == 0)
        c->props_["line-break-penalty"] = to_scm ((static_cast<double> (r.below (321)) - 160.0) / 4.0);
      uint32_t page = r.below (3);
      if (page != 0)
        c->props_["page-break-permission"] = page == 1 ? allow : force;
      uint32_t turn = r.below (3);
      if (turn != 0)
        c->props_["page-turn-permission"] = turn == 1 ? allow : force;
      if (r.below (4) == 0)
        c->props_["page-break-penalty"] = to_scm (r.below (400) / 4.0);
      if (r.below (4) == 0)
        c->props_["page-turn-penalty"] = to_scm (r.below (400) / 4.0);
    }
  for (vsize i = 1; i + 1 < n; i++)
    if (r.below (6) == 0)
      {
        cols[i]->props_["keep-inside-line"] = SCM_BOOL_T;
        // Not zero: a real extent is translated by its offset, which turns
        // -0.0 into 0.0.
        Real left = -((1 + r.below (8)) / 4.0);
        Real right = r.below (9) / 4.0;
        cols[i]->x_extent_ = Interval (left, right);
      }

  // Non-musical columns are broken.
  for (vsize i = 0; i < n; i += 2)
    {
      cols[i]->pieces_[0] = piece (cols[i], 1);
      cols[i]->pieces_[1] = piece (cols[i], 2);
    }
  for (vsize i = 0; i < n; i++)
    if (loose[i])
      cols[i]->objects_["between-cols"] = scm_cons (cols[i - 1]->self_scm (), cols[i + 1]->self_scm ());

  // Springs from each column, and from its piece at the start of a line,
  // to the next two columns and to their pieces at the end of a line.
  for (vsize i = 0; i + 1 < n; i++)
    for (vsize j = i + 1; j <= i + 2 && j < n; j++)
      for (int from = 0; from < 2; from++)
        for (int to = 0; to < 2; to++)
          {
            Paper_column *l = from ? cols[i]->pieces_[1] : cols[i];
            Paper_column *rc = to ? cols[j]->pieces_[0] : cols[j];
            if (!l || !rc)
              continue;
            if (r.below (12) == 0)
              continue;
            Real ideal = (1 + r.below (20000)) / 977.0;
            Real min_dist = ideal * (r.below (100) / 128.0);
            if (r.below (8) == 0)
              min_dist = ideal * 1.5;
            Spring sp (ideal, min_dist);
            if (r.below (3) == 0)
              sp.set_inverse_stretch_strength (r.below (20000) / 977.0);
            if (r.below (3) == 0)
              sp.set_inverse_compress_strength (r.below (20000) / 977.0);
            springs[std::make_pair (static_cast<Grob *> (l), static_cast<Grob *> (rc))] = sp;
          }

  uint32_t rods = r.below (static_cast<uint32_t> (n));
  for (uint32_t k = 0; k < rods; k++)
    {
      vsize i = r.below (static_cast<uint32_t> (n - 1));
      vsize j = i + 1 + r.below (3);
      bool from_piece = r.below (2) == 1;
      bool to_piece = r.below (2) == 1;
      Real dist = r.below (2000) / 64.0;
      if (j >= n)
        continue;
      Paper_column *l = from_piece && cols[i]->pieces_[1] ? cols[i]->pieces_[1] : cols[i];
      Paper_column *rc = to_piece && cols[j]->pieces_[0] ? cols[j]->pieces_[0] : cols[j];
      add_rod (l, rc, dist);
    }

  Output_def layout;
  Real line_width = 20 + r.below (1600) / 8.0;
  layout.variables_["line-width"] = to_scm (line_width);
  Real indent = 0;
  if (r.below (3) == 0)
    {
      indent = r.below (80) / 8.0;
      layout.variables_["indent"] = to_scm (indent);
    }
  if (r.below (4) == 0)
    layout.variables_["short-indent"] = to_scm (r.below (40) / 8.0);
  uint32_t ragged_right = r.below (4);
  if (ragged_right < 2)
    layout.variables_["ragged-right"] = ragged_right == 0 ? SCM_BOOL_T : SCM_BOOL_F;
  uint32_t ragged_last = r.below (4);
  if (ragged_last < 2)
    layout.variables_["ragged-last"] = ragged_last == 0 ? SCM_BOOL_T : SCM_BOOL_F;
  if (r.below (2) == 0)
    layout.variables_["system-system-spacing"] = spacing_spec (r, true, true, true);
  if (r.below (3) == 0)
    layout.variables_["page-breaking-system-system-spacing"] = spacing_spec (r, false, false, true);
  if (r.below (2) == 0)
    layout.variables_["score-system-spacing"] = spacing_spec (r, false, true, true);
  if (r.below (2) == 0)
    layout.variables_["score-markup-spacing"] = spacing_spec (r, true, true, true);

  System system;
  system.columns_ = cols;
  Paper_score pscore;
  pscore.layout_ = &layout;
  pscore.system_ = &system;

  put ("columns %zu\n", n);

  std::vector<Real> forces = get_line_forces (cols, line_width, indent, ragged_right == 0);
  put ("forces");
  for (Real f : forces)
    num (f);
  put ("\n");

  for (int ragged = 0; ragged < 2; ragged++)
    {
      std::vector<Column_x_positions> whole;
      whole.push_back (get_line_configuration (cols, line_width - indent, indent, ragged == 1));
      dump (whole);
    }

  {
    Constrained_breaking breaking (&pscore);
    put ("systems %zu %zu\n", breaking.min_system_count (0, VPOS), breaking.max_system_count (0, VPOS));
    dump (breaking.best_solution (0, VPOS));
    for (vsize count = 1; count <= 4; count++)
      {
        dump (breaking.solve (0, VPOS, count));
        dump (breaking.line_details (0, VPOS, count));
      }
  }

  std::vector<vsize> breaks = pscore.get_break_indices ();
  if (breaks.size () >= 3)
    {
      // Breaking that may start in the middle, as page breaking does it.
      std::vector<vsize> starts;
      starts.push_back (0);
      starts.push_back (breaks[1 + r.below (static_cast<uint32_t> (breaks.size () - 2))]);
      Constrained_breaking breaking (&pscore, starts);
      vsize ends[] = {1, 2, VPOS, VPOS};
      vsize begins[] = {0, 1, 0, 1};
      for (int k = 0; k < 4; k++)
        {
          vsize start = begins[k];
          vsize end = ends[k];
          put ("part %zu %d systems %zu %zu\n", start, end == VPOS ? -1 : static_cast<int> (end), breaking.min_system_count (start, end),
               breaking.max_system_count (start, end));
          for (vsize count = 1; count <= 3; count++)
            {
              dump (breaking.line_details (start, end, count));
              dump (breaking.solve (start, end, count));
            }
          dump (breaking.best_solution (start, end));
        }
    }
}

int
main (int argc, char **argv)
{
  bool full = argc > 1 && std::string (argv[1]) == "full";
  const int count = 1500;

  for (int seed = 0; seed < count; seed++)
    {
      out.clear ();
      breaking_scenario (seed);

      if (full)
        printf ("scenario %d\n%s", seed, out.c_str ());
      else
        {
          // FNV-1a
          uint64_t hash = 0xcbf29ce484222325ULL;
          for (unsigned char c : out)
            hash = (hash ^ c) * 0x100000001b3ULL;
          printf ("%d %016llx %zu\n", seed, static_cast<unsigned long long> (hash), out.size ());
        }
    }
  return 0;
}
