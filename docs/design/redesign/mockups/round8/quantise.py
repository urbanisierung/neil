# Quantise every PNG of round 8 to a 64-colour palette (no dither, optimised). Octree, not median cut: median cut turned the small red ask marks brown. python3 quantise.py [colours]
import sys,glob,os
from PIL import Image
n=int(sys.argv[1]) if len(sys.argv)>1 else 64
here=os.path.dirname(os.path.abspath(__file__))
for p in sorted(glob.glob(here+'/*.png')+glob.glob(here+'/blitz/*.png')):
    im=Image.open(p)
    if im.mode=='P':continue
    im.convert('RGB').quantize(colors=n,method=Image.Quantize.FASTOCTREE,dither=Image.Dither.NONE).save(p,optimize=True)
