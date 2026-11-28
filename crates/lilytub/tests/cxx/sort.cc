// Records what libc++'s std::sort, std::stable_sort and heap functions do
// with pseudo-random input full of equal keys: a digest of the sequence of
// comparisons and of the resulting order, and the number of comparisons.
// See run.sh.  The tests in crates/lilytub/src/cxx_sort.rs replay exactly
// these scenarios: any change here must be mirrored there.

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

struct Rng
{
  uint64_t s;
  uint64_t next ()
  {
    s += 0x9e3779b97f4a7c15ULL;
    uint64_t z = s;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
  }
  uint64_t below (uint64_t n) { return next () % n; }
};

struct Digest
{
  uint64_t h = 0xcbf29ce484222325ULL;
  void add (uint64_t x)
  {
    for (int i = 0; i < 8; i++)
      {
        h ^= (x >> (8 * i)) & 0xff;
        h *= 0x00000100000001b3ULL;
      }
  }
};

struct Entry
{
  int key;
  int id;
};

// The same, but not trivially copy-assignable: std::stable_sort then
// merges even short ranges.
struct Entry0
{
  int key;
  int id;
  Entry0 (int k, int i) : key (k), id (i) {}
  Entry0 (Entry0 const &o) : key (o.key), id (o.id) {}
  Entry0 &operator= (Entry0 const &o)
  {
    key = o.key;
    id = o.id;
    return *this;
  }
};

static Digest calls;
static uint64_t ncalls;

template <class E>
static bool
less (E const &a, E const &b)
{
  calls.add ((uint64_t (uint32_t (a.id)) << 32) | uint32_t (b.id));
  ncalls++;
  return a.key < b.key;
}

static std::vector<int>
keys (Rng &rng, size_t size, int range, int pattern)
{
  std::vector<int> k;
  for (size_t i = 0; i < size; i++)
    k.push_back (int (rng.below (range)));
  switch (pattern)
    {
    case 0:
      break;
    case 1:
      std::sort (k.begin (), k.end ());
      break;
    case 2:
      std::sort (k.begin (), k.end ());
      std::reverse (k.begin (), k.end ());
      break;
    case 3:
      std::sort (k.begin (), k.end ());
      for (int j = 0; j < 3; j++)
        if (size > 0)
          {
            size_t i = rng.below (size);
            k[i] = int (rng.below (range));
          }
      break;
    default:
      {
        std::sort (k.begin (), k.end ());
        std::vector<int> a, b;
        for (size_t i = 0; i < k.size (); i++)
          (i % 2 == 0 ? a : b).push_back (k[i]);
        std::reverse (b.begin (), b.end ());
        a.insert (a.end (), b.begin (), b.end ());
        k = a;
      }
    }
  return k;
}

template <class E>
static void
finish (std::vector<E> const &v, char const *algorithm, size_t size, int range,
        int pattern)
{
  for (auto const &e : v)
    calls.add (uint32_t (e.id));
  printf ("%s %zu %d %d %016llx %llu\n", algorithm, size, range, pattern,
          (unsigned long long) calls.h, (unsigned long long) ncalls);
}

static void
run (std::vector<int> const &k, std::string const &algorithm, size_t size,
     int range, int pattern)
{
  calls = Digest ();
  ncalls = 0;
  if (algorithm == "stable0")
    {
      std::vector<Entry0> v;
      for (size_t i = 0; i < k.size (); i++)
        v.emplace_back (k[i], int (i));
      std::stable_sort (v.begin (), v.end (), less<Entry0>);
      finish (v, algorithm.c_str (), size, range, pattern);
      return;
    }
  std::vector<Entry> v;
  for (size_t i = 0; i < k.size (); i++)
    v.push_back (Entry {k[i], int (i)});
  if (algorithm == "sort")
    std::sort (v.begin (), v.end (), less<Entry>);
  else if (algorithm == "stable")
    std::stable_sort (v.begin (), v.end (), less<Entry>);
  else
    {
      for (size_t i = 1; i <= v.size (); i++)
        std::push_heap (v.begin (), v.begin () + i, less<Entry>);
      for (size_t i = v.size (); i >= 1; i--)
        std::pop_heap (v.begin (), v.begin () + i, less<Entry>);
      std::make_heap (v.begin (), v.end (), less<Entry>);
      std::sort_heap (v.begin (), v.end (), less<Entry>);
    }
  finish (v, algorithm.c_str (), size, range, pattern);
}

// McIlroy, "A killer adversary for quicksort" (1999).
static std::vector<int> val;
static int gas, nsolid, candidate;

static bool
cmp (int const &a, int const &b)
{
  int x = a, y = b;
  calls.add ((uint64_t (uint32_t (x)) << 32) | uint32_t (y));
  ncalls++;
  if (val[x] == gas && val[y] == gas)
    {
      if (x == candidate)
        val[x] = nsolid++;
      else
        val[y] = nsolid++;
    }
  if (val[x] == gas)
    candidate = x;
  else if (val[y] == gas)
    candidate = y;
  return val[x] < val[y];
}

static void
antiqsort (int n)
{
  calls = Digest ();
  ncalls = 0;
  val.assign (n, n);
  gas = n;
  nsolid = 0;
  candidate = 0;
  std::vector<int> ptr;
  for (int i = 0; i < n; i++)
    ptr.push_back (i);
  std::sort (ptr.begin (), ptr.end (), cmp);
  for (int p : ptr)
    calls.add (uint32_t (p));
  printf ("antiqsort %d %016llx %llu\n", n, (unsigned long long) calls.h,
          (unsigned long long) ncalls);
}

int
main ()
{
  Rng rng {42};
  std::vector<size_t> sizes;
  for (size_t s = 0; s <= 300; s++)
    sizes.push_back (s);
  for (size_t s : {383, 500, 511, 512, 513, 640, 1000, 1023, 1024, 1025, 1500,
                   2048, 3000, 5000})
    sizes.push_back (s);
  for (size_t size : sizes)
    for (int range : {1, 2, 3, 7, std::max (int (size) / 4, 1),
                      std::max (int (size) * 4, 1)})
      for (int pattern = 0; pattern < 5; pattern++)
        {
          std::vector<int> k = keys (rng, size, range, pattern);
          for (char const *algorithm : {"sort", "stable", "stable0", "heap"})
            {
              if (!strcmp (algorithm, "heap") && pattern != 0)
                continue;
              run (k, algorithm, size, range, pattern);
            }
        }
  for (int n : {24, 100, 128, 129, 200, 500, 1000, 2000, 5000})
    antiqsort (n);

  Rng rng2 {7};
  std::vector<size_t> dsizes;
  for (size_t s = 0; s <= 300; s++)
    dsizes.push_back (s);
  for (size_t s : {500, 1000, 1025, 3000})
    dsizes.push_back (s);
  for (size_t size : dsizes)
    for (int pattern = 0; pattern < 3; pattern++)
      {
        std::vector<double> v;
        for (size_t i = 0; i < size; i++)
          switch (rng2.below (4))
            {
            case 0:
              v.push_back (0.0);
              break;
            case 1:
              v.push_back (-0.0);
              break;
            default:
              v.push_back (double (rng2.below (5)) - 2.0);
            }
        if (pattern == 1)
          std::sort (v.begin (), v.end ());
        else if (pattern == 2)
          std::reverse (v.begin (), v.end ());
        std::sort (v.begin (), v.end ());
        Digest d;
        for (double x : v)
          {
            uint64_t bits;
            memcpy (&bits, &x, sizeof bits);
            d.add (bits);
          }
        printf ("double %zu %d %016llx\n", size, pattern,
                (unsigned long long) d.h);
      }
}
