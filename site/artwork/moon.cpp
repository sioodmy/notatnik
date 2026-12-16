#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
using namespace std;
double rng(int x, int y) {
  unsigned a = x * 32416721u + y * 13583761u;
  a ^= a >> 16;
  a *= 0x7feb352d;
  a ^= a >> 15;
  a *= 0x846ca68b;
  a ^= a >> 16;
  return a / 2147483648. - 1;
}
double n(double x, double y) {
  int i = floor(x), j = floor(y);
  double a = x - i, b = y - j;
  a = a * a * (3 - 2 * a);
  b = b * b * (3 - 2 * b);
  return (1 - b) * (rng(i, j) * (1 - a) + rng(i + 1, j) * a) +
         b * (rng(i, j + 1) * (1 - a) + rng(i + 1, j + 1) * a);
}
const int W = 3600, H = 950, Z = 3900;
float h[Z][W];
unsigned char pixels[H][W][4];
double sq(double x) { return x * x; }
int main() {
#pragma omp parallel for
  for (int z = 0; z < Z; z++)
    for (int x = 0; x < W; x++) {
      double X = x / 3600., Y = z / 3600.;
      double a = x * .0026 + 3, b = z * .0028 - 20;
      a += .29 * n(a * 1.6, b * 1.6);
      b += .25 * n(a, b);
      double r = 0, amp = 93;
      for (int k = 0; k < 11; k++) {
        double d = .45 - abs(n(a, b));
        r += amp * d;
        double u = 1.81 * a - .93 * b;
        b = .93 * a + 1.81 * b;
        a = u;
        amp *= .54;
      }
      double base = 225 + 245 * exp(-sq((X - .91) / .19)) +
                    95 * exp(-sq((X - .03) / .16)) -
                    85 * exp(-sq((X - .42) / .24));
      double ridge = exp(-sq((Y - .26 - .05 * sin(13 * X)) / .145));
      double f = base * ridge +
                 205 * exp(-sq((Y - .55 - .06 * sin(9 * X)) / .17)) +
                 200 * exp(-sq((Y - .85) / .22));
      h[z][x] = f + (1 + ridge * .79) * r + 55 * n(a * .0003, b * .0003);
    }
#pragma omp parallel for
  for (int x = 1; x < W - 1; x++) {
    for (int z = 1; z < Z - 1; z++) {
      int y = H - (int)(h[z][x] + (1800 - z) * .165);
      if (y >= H)
        continue;
      double dx = (h[z][x + 1] - h[z][x - 1]) * .5,
             dz = (h[z + 1][x] - h[z - 1][x]) * .5;
      double light =
          max(0., (.85 * dx + .39 - .36 * dz) / sqrt(1 + dx * dx + dz * dz));
      for (float t = 2; t < 850 && t < x; t = t * 1.052 + 1) {
        if (h[z - int(t * .42) > 0 ? z - int(t * .42) : 0][x - int(t)] >
            h[z][x] + .46 * t) {
          light *= .046;
          break;
        }
      }
      double v = 12 + max(0., (1600 - z) * .028) + light * 200 + 8 * rng(x, z);
      for (int j = max(y, 0); j < min(y + 25, H); j++) {
        auto p = pixels[j][x];
        double k = clamp(v * (1 - .83 * pow(j / (double)H, 3)), 4., 247.);
        p[0] = k * 1.03;
        p[1] = k * 1.01;
        p[2] = k * .97;
        p[3] = 255;
      }
    }
  }
  fwrite(pixels, 1, sizeof pixels, stdout);
}
