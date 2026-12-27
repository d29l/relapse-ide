import sys,math
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.recordingPen import DecomposingRecordingPen
src,out,scale,wdth=sys.argv[1],sys.argv[2],float(sys.argv[3]),float(sys.argv[4])
def build(wght,style,slant):
    f=TTFont(src); f=instantiateVariableFont(f,{'wdth':wdth,'wght':wght},inplace=False)
    gs=f.getGlyphSet(); upm=f['head'].unitsPerEm; adv=round(0.55*upm)
    new={}
    for n in f.getGlyphOrder():
        a,_=f['hmtx'][n]
        sx=scale; w=a*sx; dx=(adv-w)/2 if a else 0
        t=TTGlyphPen(None); rec=DecomposingRecordingPen(gs); gs[n].draw(rec)
        rec.replay(TransformPen(t,(sx,0,math.tan(math.radians(slant))*scale,scale,dx-(math.tan(math.radians(slant))*0.23*upm if slant else 0),0)))
        new[n]=(t.glyph(),adv if a else 0)
    for n,(g,a) in new.items():
        f['glyf'][n]=g; g.recalcBounds(f['glyf']); f['hmtx'][n]=(a,getattr(g,'xMin',0) or 0)
    for t in ('DSIG','GPOS','gvar','HVAR','MVAR','STAT','avar','fvar','fpgm','prep','cvt '):
        if t in f: del f[t]
    fam='Relapse Mono'; nm=f['name']; nm.names=[r for r in nm.names if r.nameID in (0,13,14)]
    for i,s in ((1,fam),(2,style),(4,f'{fam} {style}'.replace(' Regular','')),(6,'RelapseMono-'+style.replace(' ','')),(3,'RelapseMono-'+style),(5,'Version 1.0'),(10,'Inconsolata, resized to the width of common code fonts')):
        nm.setName(s,i,3,1,0x409)
    b='Bold' in style; it='Italic' in style
    f['OS/2'].usWeightClass=700 if 'Bold' in style else 400; f['OS/2'].usWidthClass=5
    f['OS/2'].fsSelection=(0x20 if b else 0)|(1 if it else 0)|(0 if b or it else 0x40); f['head'].macStyle=(1 if b else 0)|(2 if it else 0)
    f['OS/2'].xAvgCharWidth=adv; f['hhea'].advanceWidthMax=adv; f['post'].isFixedPitch=1; f['post'].italicAngle=-slant
    f.save(f'{out}/RelapseMono-{style.replace(" ","")}.ttf')
for a in ((520,'Regular',0),(520,'Italic',10),(700,'Bold',0),(700,'Bold Italic',10)): build(*a)
