// Drives upstream's Skyline, Skyline_pair, Spring and Simple_spacer classes
// through pseudo-random scenarios.  See run.sh.
//
//   harness SECTION         print a digest of the results of each scenario
//   harness SECTION full    print the results themselves
//
// The unit tests in crates/lilypot/src/{skyline,spring,simple_spacer}.rs
// replay exactly these scenarios: any change here must be mirrored there.
//
// Numbers are printed as the bit pattern of the double, so that the
// comparison is exact; NaN is printed as "nan" whatever its sign.

#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

// The scenarios inspect the internal state of the classes.
#define private public
#include "box.hh"
#include "simple-spacer.hh"
#include "skyline-pair.hh"
#include "skyline.hh"
#include "spring.hh"
#undef private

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

// Messages go to stderr: the Rust tests cannot observe them.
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

  // A multiple of 1/denom from -range/denom to range/denom.
  double grid (int range, double denom)
  {
    int k = static_cast<int> (below (2 * range + 1)) - range;
    return static_cast<double> (k) / denom;
  }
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

/****************************************************************/

static void
dump (const char *tag, Skyline const &s)
{
  put ("%s %d %zu", tag, static_cast<int> (s.sky_), s.buildings_.size ());
  for (auto const &b : s.buildings_)
    {
      num (b.x_[LEFT]);
      num (b.x_[RIGHT]);
      num (b.y_intercept_);
      num (b.slope_);
    }
  put ("\n");
}

static void
dump_scalars (const char *tag, Skyline const &s)
{
  put ("%s", tag);
  num (s.left ());
  num (s.right ());
  num (s.max_height ());
  num (s.max_height_position ());
  flag (s.is_empty ());
  put (" %d\n", static_cast<int> (s.direction ()));
}

static void
dump_pair (const char *tag, Skyline_pair const &p)
{
  put ("%s", tag);
  num (p.left ());
  num (p.right ());
  flag (p.is_empty ());
  put ("\n");
  dump ("pair-down", p[DOWN]);
  dump ("pair-up", p[UP]);
}

static void
skyline_scenario (int seed)
{
  Rng r (seed);
  bool coarse = seed % 2 == 0;
  int range = coarse ? 6 : 500000;
  double denom = coarse ? 2.0 : 977.0;

  // Coarse boxes can have zero width or height, and often share edges.
  // Some boxes are empty on one axis; the constructors must skip them.
  uint32_t n = coarse ? r.below (13) : 24 + r.below (60);
  std::vector<Box> boxes;
  for (uint32_t i = 0; i < n; i++)
    {
      double x0 = r.grid (range, denom);
      double width = coarse ? r.below (5) / 2.0 : (1 + r.below (20000)) / denom;
      double y0 = r.grid (range, denom);
      double height = coarse ? r.below (5) / 2.0 : (1 + r.below (20000)) / denom;
      Box b (Interval (x0, x0 + width), Interval (y0, y0 + height));
      uint32_t kind = r.below (10);
      if (kind == 0)
        b[X_AXIS].set_empty ();
      else if (kind == 1)
        b[Y_AXIS].set_empty ();
      boxes.push_back (b);
    }
  // Not a multiple of the coarse grid, so that the padding buildings of
  // different corners do not start at the same place.
  double pad = (1 + r.below (6)) / 7.0;
  double shift = r.grid (range, denom);
  double raise = r.grid (range, denom);

  for (Axis a : {X_AXIS, Y_AXIS})
    {
      for (Direction sky : {DOWN, UP})
        {
          Skyline s (boxes, a, sky);
          dump ("boxes", s);
          dump_scalars ("scalars", s);
          Skyline p = s.padded (pad);
          dump ("padded", p);
          p.shift (shift);
          p.raise (raise);
          dump ("moved", p);
          dump_scalars ("moved-scalars", p);
          s.set_minimum_height (raise);
          dump ("minimum-height", s);
          s.clear ();
          dump ("cleared", s);
        }
      Skyline_pair sp (boxes, a);
      dump_pair ("pair", sp);
      sp.pad (pad);
      sp.shift (shift);
      sp.raise (raise);
      dump_pair ("pair-moved", sp);
    }

  std::vector<Drul_array<Offset>> segments[2];
  for (auto &segs : segments)
    {
      uint32_t m = coarse ? r.below (13) : 24 + r.below (60);
      for (uint32_t i = 0; i < m; i++)
        {
          double x1 = r.grid (range, denom);
          double y1 = r.grid (range, denom);
          double x2 = r.grid (range, denom);
          double y2 = r.grid (range, denom);
          segs.push_back ({{x1, y1}, {x2, y2}});
        }
    }

  for (Axis a : {X_AXIS, Y_AXIS})
    {
      Skyline up (segments[0], a, UP);
      Skyline down (segments[1], a, DOWN);
      dump ("segments-up", up);
      dump ("segments-down", down);
      dump_scalars ("up-scalars", up);
      dump_scalars ("down-scalars", down);
      put ("points");
      for (Offset p : down.to_points (a))
        {
          num (p[X_AXIS]);
          num (p[Y_AXIS]);
        }
      put ("\ndistance");
      num (up.distance (down));
      num (up.touching_point (down));
      num (down.distance (up, pad));
      num (down.touching_point (up, pad));
      put ("\nheights");
      for (int i = 0; i < 6; i++)
        {
          double x = r.grid (range, denom);
          num (up.height (x));
          num (down.height (x));
        }
      put ("\n");
      Skyline other_up (segments[1], a, UP);
      up.merge (other_up);
      dump ("merged", up);

      std::vector<Skyline_pair> pairs;
      pairs.push_back (Skyline_pair (boxes, a));
      pairs.push_back (Skyline_pair (segments[0], a));
      pairs.push_back (Skyline_pair (segments[1], a));
      Skyline_pair all (pairs);
      dump_pair ("pairs", all);
      Skyline_pair merged (segments[0], a);
      merged.merge (pairs[0]);
      dump_pair ("pair-merged", merged);
    }

  for (uint32_t i = 0; i < n && i < 3; i++)
    {
      dump ("box", Skyline (boxes[i], X_AXIS, UP));
      dump ("box", Skyline (boxes[i], Y_AXIS, DOWN));
      dump_pair ("box-pair", Skyline_pair (boxes[i], Y_AXIS));
    }
}

static void
skyline_special_cases ()
{
  dump ("default", Skyline ());
  dump_pair ("default-pair", Skyline_pair ());

  // A skyline without any building: only these constructors make one.
  Box empty_box;
  Skyline nothing (empty_box, X_AXIS, UP);
  dump ("nothing", nothing);
  dump_scalars ("nothing-scalars", nothing);
  // Padding it reports a programming error and gives an empty skyline.
  dump ("nothing-padded", nothing.padded (1.0));
  Skyline some (Box (Interval (0, 1), Interval (0, 2)), X_AXIS, UP);
  some.merge (nothing);
  dump ("some", some);
  nothing.merge (some);
  dump ("nothing-merged", nothing);
  dump ("no-pairs", Skyline (std::vector<Skyline_pair> (), DOWN));
  dump_pair ("no-pairs-pair", Skyline_pair (std::vector<Skyline_pair> ()));
  std::vector<Skyline_pair> one_pair;
  one_pair.push_back (Skyline_pair (Box (Interval (0, 1), Interval (0, 2)), X_AXIS));
  dump_pair ("one-pair", Skyline_pair (one_pair));

  // Only the exact empty interval makes a box empty: a box with reversed
  // ends is used as it is.
  std::vector<Box> reversed;
  reversed.push_back (Box (Interval (0, 2), Interval (0, 1)));
  reversed.push_back (Box (Interval (3, 1), Interval (0, 2)));
  reversed.push_back (Box (Interval (4, 5), Interval (3, -1)));
  dump_pair ("reversed", Skyline_pair (reversed, X_AXIS));
  dump_pair ("reversed-y", Skyline_pair (reversed, Y_AXIS));

  // Infinite boxes, and too steep a roof.
  std::vector<Box> boxes;
  boxes.push_back (Box (Interval (-infinity_f, 0), Interval (-1, 1)));
  boxes.push_back (Box (Interval (2, infinity_f), Interval (-infinity_f, 3)));
  boxes.push_back (Box (Interval (-1, 5), Interval (0, infinity_f)));
  dump_pair ("infinite", Skyline_pair (boxes, X_AXIS));
  dump_pair ("infinite-y", Skyline_pair (boxes, Y_AXIS));
  // An infinitely high building over an empty skyline: inf - inf.
  Skyline infinite_up (boxes, X_AXIS, UP);
  Skyline empty_down (DOWN);
  put ("undefined-distance");
  num (infinite_up.distance (empty_down));
  num (infinite_up.touching_point (empty_down));
  num (empty_down.distance (infinite_up, 0.5));
  num (empty_down.touching_point (infinite_up, 0.5));
  put ("\n");
  std::vector<Drul_array<Offset>> steep;
  steep.push_back ({{0, 0}, {1e-7, 1}});
  steep.push_back ({{3, 5}, {2, -5e6}});
  Skyline steep_sky (steep, X_AXIS, UP);
  dump ("steep", steep_sky);
  dump ("steep-padded", steep_sky.padded (0.25));
  dump ("negative-padding", steep_sky.padded (-1));

  // Roofs that cross although they are nearly parallel.
  std::vector<Drul_array<Offset>> nearly_parallel;
  nearly_parallel.push_back ({{0, 0}, {10, 1}});
  nearly_parallel.push_back ({{0, -0.0001}, {10, 1.0004}});
  nearly_parallel.push_back ({{1, 0.5}, {9, 0.50001}});
  dump_pair ("nearly-parallel", Skyline_pair (nearly_parallel, X_AXIS));

  // Buildings: comparisons, also of parallel roofs.  (Upstream defines
  // Building::height and Building::intersection_x inline in skyline.cc,
  // so they cannot be called from here.)
  Building flat (0, 1, 1, 4);
  Building rising (1, 0, 3, 3);
  Building left_end (-infinity_f, 2, 2, 0);
  put ("buildings");
  flag (flat.above (rising, 1));
  flag (rising.above (flat, 1));
  flag (rising.above (flat, 3));
  flag (flat.above (flat, 2));
  flag (left_end.above (flat, -infinity_f));
  flag (flat.above (left_end, infinity_f));
  put ("\n");
}

/****************************************************************/

static void
dump (const char *tag, Spring const &s)
{
  put ("%s", tag);
  num (s.ideal_distance ());
  num (s.min_distance ());
  num (s.inverse_stretch_strength ());
  num (s.inverse_compress_strength ());
  num (s.blocking_force ());
  put ("\n");
}

// Mostly ordinary values, sometimes ones that the setters must refuse.
static double
spring_value (Rng &r)
{
  uint32_t k = r.below (16);
  switch (k)
    {
    case 0:
      return 0.0;
    case 1:
      return -1.5;
    case 2:
      return infinity_f;
    case 3:
      return -infinity_f;
    case 4:
      return NAN;
    case 5:
      return 1e300;
    case 6:
      return r.grid (40, 7.0);
    default:
      return r.below (41) / 8.0;
    }
}

static Spring
random_spring (Rng &r)
{
  double ideal = spring_value (r);
  double min_dist = spring_value (r);
  return Spring (ideal, min_dist);
}

static void
spring_scenario (int seed)
{
  Rng r (seed);

  Spring s = random_spring (r);
  dump ("new", s);
  for (int step = 0; step < 8; step++)
    {
      uint32_t op = r.below (8);
      double v = spring_value (r);
      switch (op)
        {
        case 0:
          s *= v;
          break;
        case 1:
          s.set_blocking_force (v);
          break;
        case 2:
          s.ensure_min_distance (v);
          break;
        case 3:
          s.set_inverse_stretch_strength (v);
          break;
        case 4:
          s.set_inverse_compress_strength (v);
          break;
        case 5:
          s.set_default_strength ();
          break;
        case 6:
          s.set_min_distance (v);
          break;
        default:
          s.set_ideal_distance (v);
          break;
        }
      put ("op %u ", op);
      dump ("state", s);
      put ("lengths");
      num (s.length (v));
      num (s.length (-infinity_f));
      num (s.length (-0.5));
      num (s.length (0.0));
      num (s.length (0.75));
      put ("\n");
    }

  uint32_t count = r.below (5);
  std::vector<Spring> springs;
  for (uint32_t i = 0; i < count; i++)
    springs.push_back (random_spring (r));
  dump ("merged", merge_springs (springs));
  Spring t = random_spring (r);
  put ("greater");
  flag (s > t);
  flag (t > s);
  put ("\n");
}

static void
spring_special_cases ()
{
  dump ("default", Spring ());
  dump ("zero", Spring (0, 0));
  dump ("blocked", Spring (1, 2));
  Spring fixed (1, 2);
  fixed.set_inverse_stretch_strength (0);
  dump ("fixed", fixed);
  put ("fixed-lengths");
  num (fixed.length (-1));
  num (fixed.length (10));
  num (fixed.length (infinity_f));
  put ("\n");
}

/****************************************************************/

static void
dump (Simple_spacer const &spacer)
{
  put ("springs %zu\n", spacer.springs_.size ());
  for (auto const &s : spacer.springs_)
    dump ("spring", s);
}

static void
spacer_scenario (int seed)
{
  Rng r (seed);
  // With many springs, upstream's result depends on how std::sort orders
  // springs with equal blocking forces, so big scenarios avoid such ties:
  // no rods, and strengths that make equal blocking forces improbable.
  bool big = seed % 4 == 3;

  Simple_spacer spacer;
  uint32_t n = big ? 24 + r.below (40) : r.below (9);
  for (uint32_t i = 0; i < n; i++)
    {
      if (big)
        {
          double ideal = (1 + r.below (100000)) / 977.0;
          double min_dist = r.below (100000) / 977.0;
          double stretch = (1 + r.below (100000)) / 977.0;
          double compress = (1 + r.below (100000)) / 977.0;
          Spring sp (ideal, min_dist);
          sp.set_inverse_stretch_strength (stretch);
          sp.set_inverse_compress_strength (compress);
          spacer.add_spring (sp);
        }
      else
        {
          double ideal = r.below (41) / 8.0;
          double min_dist = r.below (41) / 8.0;
          uint32_t mode = r.below (4);
          double strength = r.below (8) / 4.0;
          Spring sp (ideal, min_dist);
          if (mode == 1 || mode == 3)
            sp.set_inverse_compress_strength (strength);
          if (mode == 2 || mode == 3)
            sp.set_inverse_stretch_strength (strength);
          spacer.add_spring (sp);
        }
    }

  if (!big)
    {
      uint32_t rods = r.below (6);
      for (uint32_t i = 0; i < rods; i++)
        {
          // The ends can be equal or in the wrong order.
          uint32_t left = r.below (n + 1);
          uint32_t right = r.below (n + 1);
          uint32_t kind = r.below (12);
          double dist = r.below (81) / 4.0;
          if (kind == 0)
            dist = infinity_f;
          else if (kind == 1)
            dist = -dist;
          else if (kind == 2)
            dist = NAN;
          spacer.add_rod (left, right, dist);
        }
    }
  dump (spacer);

  for (int trial = 0; trial < 5; trial++)
    {
      double line_len = r.below (401) / 8.0;
      if (big)
        line_len *= 40;
      uint32_t kind = r.below (16);
      if (kind == 0)
        line_len = infinity_f;
      else if (kind == 1)
        line_len = 0;
      bool ragged = r.below (2) == 1;

      Simple_spacer::Solution sol = spacer.solve (line_len, ragged);
      put ("solve");
      num (line_len);
      flag (ragged);
      num (sol.force_);
      flag (sol.fits_);
      num (spacer.force_penalty (line_len, sol.force_, ragged));
      num (spacer.configuration_length (sol.force_));
      put ("\npositions");
      for (double p : spacer.spring_positions (sol.force_, ragged))
        num (p);
      put ("\n");
    }
}

/****************************************************************/

int
main (int argc, char **argv)
{
  std::string section = argc > 1 ? argv[1] : "";
  bool full = argc > 2 && std::string (argv[2]) == "full";

  typedef void (*Scenario) (int);
  void (*special) () = nullptr;
  Scenario scenario = nullptr;
  int count = 0;
  if (section == "skyline")
    {
      special = skyline_special_cases;
      scenario = skyline_scenario;
      count = 300;
    }
  else if (section == "spring")
    {
      special = spring_special_cases;
      scenario = spring_scenario;
      count = 2000;
    }
  else if (section == "simple-spacer")
    {
      scenario = spacer_scenario;
      count = 2000;
    }
  else
    {
      fprintf (stderr, "usage: harness skyline|spring|simple-spacer [full]\n");
      return 2;
    }

  // -1 stands for the special cases.
  for (int seed = special ? -1 : 0; seed < count; seed++)
    {
      out.clear ();
      if (seed < 0)
        special ();
      else
        scenario (seed);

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
