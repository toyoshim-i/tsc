"""Decode the pico2_bench SWD result block (tools/swd_bench.sh ... 512 0x2007E000)."""
import sys
NAMES = ('idle O1/1 O1/4 O1/8 O1/12 O1/16 O2 O3 O4 O5 O10 O13 O14 O15 F1 F2 F3 Notch '
         'M2 M4 X1 P1 P2 P3 P4 P5 P6').split()
w = []
for line in open(sys.argv[1]):
    w += [int(x, 16) for x in line.split()[1:]]
mx = w[162:324]
print(f"{'case':7}{'events':>8}{'render':>8}{'sdm':>7}{'total':>8}{'core1':>8}{'budget':>8}")
for i, n in enumerate(NAMES):
    a = mx[3*i:3*i+3]
    b = mx[81+3*i:81+3*i+3]
    print(f'{n:7}{b[0]:8}{b[1]:8}{b[2]:7}{sum(a):8}{sum(b):8}{sum(b)/1000:7.1f}%')
