/* Two-layer grid A* for tools/maze.py (built on demand with cc -O2 -shared).
 *
 * State = (layer, cell, arrival direction); 8-way moves plus a via move.
 * Costs come from the caller as per-cell arrays: cost_t[layer][cell] (track
 * step multiplier, < 0 = blocked) and cost_v[cell] (via cost, < 0 = blocked).
 * Bends cost b45 / b90 per turn; sharper turns are not allowed. The search
 * runs inside a window [x0, x1) x [y0, y1) of the full W x H grid.
 */
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
  float f;
  int32_t s;
} item_t;

static item_t *heap;
static int heap_n, heap_cap;

static void push(float f, int32_t s) {
  if (heap_n == heap_cap) {
    heap_cap = heap_cap ? heap_cap * 2 : 1 << 16;
    heap = realloc(heap, sizeof(item_t) * heap_cap);
  }
  int i = heap_n++;
  while (i > 0) {
    int p = (i - 1) / 2;
    if (heap[p].f <= f) break;
    heap[i] = heap[p];
    i = p;
  }
  heap[i].f = f;
  heap[i].s = s;
}

static item_t pop(void) {
  item_t top = heap[0], last = heap[--heap_n];
  int i = 0;
  for (;;) {
    int c = 2 * i + 1;
    if (c >= heap_n) break;
    if (c + 1 < heap_n && heap[c + 1].f < heap[c].f) c++;
    if (heap[c].f >= last.f) break;
    heap[i] = heap[c];
    i = c;
  }
  heap[i] = last;
  return top;
}

static const int DX[8] = {1, 1, 0, -1, -1, -1, 0, 1};
static const int DY[8] = {0, -1, -1, -1, 0, 1, 1, 1};

/* starts: n_start triples (layer, x, y). tgt: [2][H][W] uint8 target mask.
 * tb: target bbox (tx0, ty0, tx1, ty1) for the heuristic.
 * out: up to max_out triples (layer, x, y), target first... returns count
 * (path from start to target) or -1. */
int astar(int W, int H, int x0, int y0, int x1, int y1,
          const float *cost_t, const float *cost_v, const uint8_t *tgt,
          const int32_t *starts, int n_start, const int32_t *tb,
          float hmin, float b45, float b90, int32_t *out, int max_out, int fast) {
  int ww = x1 - x0, wh = y1 - y0;
  long ncell = (long)ww * wh;
  long nstate = 2 * ncell * 9;
  float *g = calloc(nstate, sizeof(float));
  int32_t *par = malloc(sizeof(int32_t) * nstate);
  uint8_t *closed = calloc(nstate, 1);
  if (!g || !par || !closed) {
    free(g);
    free(par);
    free(closed);
    return -2;
  }
  /* Zero means unseen. A negative start sentinel keeps untouched pages lazy. */
  heap_n = 0;
  long plane = (long)W * H;
  int tx0 = tb[0], ty0 = tb[1], tx1 = tb[2], ty1 = tb[3];
#define HEUR(x, y)                                                    \
  ({                                                                  \
    int _dx = (x) < tx0 ? tx0 - (x) : ((x) > tx1 ? (x) - tx1 : 0);    \
    int _dy = (y) < ty0 ? ty0 - (y) : ((y) > ty1 ? (y) - ty1 : 0);    \
    int _mn = _dx < _dy ? _dx : _dy, _mx = _dx < _dy ? _dy : _dx;     \
    hmin *((_mx - _mn) + 1.41421356f * _mn);                          \
  })
#define SIDX(l, x, y, d) ((((long)(l) * wh + ((y) - y0)) * ww + ((x) - x0)) * 9 + (d))
  for (int i = 0; i < n_start; i++) {
    int l = starts[3 * i], x = starts[3 * i + 1], y = starts[3 * i + 2];
    if (x < x0 || x >= x1 || y < y0 || y >= y1) continue;
    long s = SIDX(l, x, y, 8);
    g[s] = -1;
    par[s] = -1;
    push(HEUR(x, y), (int32_t)s);
  }
  long found = -1;
  while (heap_n) {
    item_t it = pop();
    long s = it.s;
    /* During repair, expand only the first arrival at each cell. */
    long key = fast ? s / 9 : s;
    if (closed[key]) continue;
    closed[key] = 1;
    int d = s % 9;
    long c = s / 9;
    int x = c % ww + x0;
    long r = c / ww;
    int y = r % wh + y0;
    int l = r / wh;
    long gi = (long)y * W + x;
    if (tgt[l * plane + gi]) {
      found = s;
      break;
    }
    float gs = g[s] < 0 ? 0 : g[s];
    for (int nd = 0; nd < 8; nd++) {
      float bend = 0;
      if (d < 8) {
        int diff = abs(nd - d);
        if (diff > 4) diff = 8 - diff;
        if (diff >= 3) continue;
        bend = diff == 1 ? b45 : (diff == 2 ? b90 : 0);
      }
      int nx = x + DX[nd], ny = y + DY[nd];
      if (nx < x0 || nx >= x1 || ny < y0 || ny >= y1) continue;
      float cm = cost_t[l * plane + (long)ny * W + nx];
      if (cm < 0) continue;
      float step = (nd & 1) ? 1.41421356f : 1.0f;
      float ng = gs + step * cm + bend;
      long ns = SIDX(l, nx, ny, nd);
      if (!g[ns] || ng < g[ns]) {
        g[ns] = ng;
        par[ns] = (int32_t)s;
        push(ng + HEUR(nx, ny), (int32_t)ns);
      }
    }
    float cv = cost_v[gi];
    if (cv >= 0 && cost_t[(1 - l) * plane + gi] >= 0) {
      float ng = gs + cv;
      long ns = SIDX(1 - l, x, y, 8);
      if (!g[ns] || ng < g[ns]) {
        g[ns] = ng;
        par[ns] = (int32_t)s;
        push(ng + HEUR(x, y), (int32_t)ns);
      }
    }
  }
  int n = -1;
  if (found >= 0) {
    n = 0;
    for (long s = found; s >= 0 && n < max_out; s = par[s]) {
      long c = s / 9;
      int x = c % ww + x0;
      long r = c / ww;
      int y = r % wh + y0;
      int l = r / wh;
      out[3 * n] = l;
      out[3 * n + 1] = x;
      out[3 * n + 2] = y;
      n++;
    }
  }
  free(g);
  free(par);
  free(closed);
  return n;
}

/* 4-connected flood fill from (sx, sy) over cells where wall == 0; marks
 * reached cells in out (uint8). */
void flood(int W, int H, const uint8_t *wall, int sx, int sy, uint8_t *out) {
  int32_t *stack = malloc(sizeof(int32_t) * (long)W * H);
  long n = 0;
  memset(out, 0, (long)W * H);
  stack[n++] = sy * W + sx;
  out[sy * W + sx] = 1;
  while (n) {
    int32_t c = stack[--n];
    int x = c % W, y = c / W;
    const int nx[4] = {x + 1, x - 1, x, x}, ny[4] = {y, y, y + 1, y - 1};
    for (int k = 0; k < 4; k++) {
      if (nx[k] < 0 || nx[k] >= W || ny[k] < 0 || ny[k] >= H) continue;
      int32_t q = ny[k] * W + nx[k];
      if (wall[q] || out[q]) continue;
      out[q] = 1;
      stack[n++] = q;
    }
  }
  free(stack);
}
