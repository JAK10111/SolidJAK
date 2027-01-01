#!/usr/bin/env python3
"""Zweite Runde: gleiches Motiv wie gewohnt, eigene Zeichnung. Läuft nach solidjak_icons.py und ersetzt,
was dort zu weit vom gewohnten Motiv weg war. JAK mit Claude, MIT OR Apache-2.0."""
import math,os,re
import solidjak_icons as S
from solidjak_icons import *
def kapsel(a,b,r,r2=None):
    r2=r if r2 is None else r2; dx,dy=b[0]-a[0],b[1]-a[1]; l=math.hypot(dx,dy); nx,ny=-dy/l,dx/l
    return 'M%s %sA%s %s 0 0 1 %s %sL%s %sA%s %s 0 0 1 %s %sZ'%tuple(map(f,(a[0]+nx*r,a[1]+ny*r,r,r,a[0]-nx*r,a[1]-ny*r,b[0]-nx*r2,b[1]-ny*r2,r2,r2,b[0]+nx*r2,b[1]+ny*r2)))
# ---------- Roboterarm: was sich beim Ziehen bewegt, ist gefüllt ----------
SO,EL,HA=(22,44),(17,19),(46,16)
def arm_flat(n,fuss,ober,unter,zeiger=0,gelenk=0):
    i=Flat(n)
    def teil(d,voll): (i.b(d) if voll else None); i.s(d,3.6)
    teil(Pg((9,58),(13,50),(33,50),(37,58)),fuss); teil(kapsel(SO,EL,5.4),ober); teil(kapsel(EL,HA,4.6),unter)
    i.s(L((47,21),(47,27)),3.6); i.s(L((40,35),(40,29),(47,27),(54,29),(54,35)),3.6)
    if gelenk: i.b(ell(*EL,8)); i.b(ell(*SO,8))
    if zeiger: i.b(Pg((40,40),(40,62),(46,56.5),(50,64),(54.5,61.8),(50.6,54.6),(58,54)))
    i.recenter(); i.write('flat'); done.append('flat/'+n)
arm_flat('drag_none',0,0,0,1); arm_flat('drag_active',0,0,1); arm_flat('drag_subassembly',0,1,1); arm_flat('drag_assembly',1,1,1); arm_flat('drag_joint',0,0,0,gelenk=1)
def arm(n,fuss,ober,unter,zeiger=0,gelenk=0):
    @model('drag_scope_'+n)
    def _(i):
        c=lambda v,g=P1:A2 if v else g
        i.stroke(Pg((7,59),(12,50),(34,50),(39,59)),INK,OW,fill=c(fuss,P3)); i.stroke(kapsel(SO,EL,6),INK,OW,fill=c(ober)); i.stroke(kapsel(EL,HA,5),INK,OW,fill=c(unter,P2))
        for q,r in((SO,4),(EL,4)): i.stroke(ell(*q,r+(3 if gelenk else 0)),INK,OW,fill=A2 if gelenk else P1)
        i.stroke(L((47,21),(47,27)),INK,OW); i.stroke(L((40,36),(40,29),(47,27),(54,29),(54,36)),INK,OW)
        if zeiger: z=Pg((41,40),(41,62),(47,56.5),(51,64),(55.5,61.8),(51.6,54.6),(59,54)); i.stroke(z,GAP,5); i.fill(z,A3)
arm('none',0,0,0,1); arm('active',0,0,1); arm('subassembly',0,1,1); arm('assembly',1,1,1); arm('joint',0,0,0,gelenk=1)
# ---------- einfarbig ----------
F('find_kinds',Pg((8,10),(56,10),(37,34),(37,50),(27,56),(27,34)))
sq=lambda x,y:rrect(x,y,x+19,y+19,6)
F('isolate',sq(37,8),sq(8,37),sq(37,37),fill=[rrect(5.5,5.5,29.5,29.5,8)],w=4.6)
F('unisolate',fill=[rrect(x,y,x+23,y+23,8) for x in(6,35) for y in(6,35)])
F('line_width_ideal',L((7,32),(57,32)),L((7,27),(7,37)),L((57,27),(57,37)),w=3)
F('line_width_paper',L((7,20),(7,44)),L((57,20),(57,44)),fill=[rrect(12,25,52,39,3)],w=3)
R2=rrect(6,9,58,55,5)
F('panel_dock_left',R2,rrect(14,18,27,46,2),fill=[Pg((36,32),(46,25),(46,39))],w=4.2)
F('panel_dock_right',R2,rrect(37,18,50,46,2),fill=[Pg((28,32),(18,25),(18,39))],w=4.2)
F('panel_dock_bottom',R2,rrect(15,34,49,47,2),fill=[Pg((32,29),(25,19),(39,19))],w=4.2)
F('panel_float',R2,rrect(19,21,45,43,2),w=4.2)
F('panel_popout',rrect(29,24,57,52,4),'M7 48L7 34A16 16 0 0 1 15 20',fill=[Pg((26,13),(11,13),(17,27))],w=4.6)
F('reset','M14 20A23 23 0 1 1 10 38',fill=[Pg((8,7),(8,28),(28,24))])
F('reload',ellarc(32,32,21,21,200,330),ellarc(32,32,21,21,20,150),fill=[Pg((57,12),(56,31),(41,22)),Pg((7,52),(8,33),(23,42))])
def wuerfel(i,voll):
    a,b,c,m=(32,5),(56,18),(56,46),(32,32); d=Pg(a,b,c,(32,59),(8,46),(8,18))
    if voll: i.b(d)
    else: i.s(d,4.6); i.s(L((8,18),m,b),4.6); i.s(L(m,(32,59)),4.6)
def weg(i,d,w=4): i.els.append('<path d="%s" fill="none" stroke="%s" stroke-width="%s" stroke-linejoin="round" stroke-linecap="round"/>'%(d,GAP,f(w)))
def aus(teile,kerbe=2.1): # gefüllte Flächen mit Fuge dazwischen
    out=[]
    for q in teile:
        cx=sum(p[0] for p in q)/len(q); cy=sum(p[1] for p in q)/len(q); s=1-kerbe/14
        out.append(poly([(cx+(x-cx)*s,cy+(y-cy)*s) for x,y in q]))
    return out
O=[(32,4),(57,17.5),(32,31),(7,17.5)]; LI=[(7,17.5),(32,31),(32,60),(7,46.5)]; RE=[(57,17.5),(57,46.5),(32,60),(32,31)]
F('select_bodies',fill=aus([O,LI,RE]))
F('select_faces_edges',Pg((32,5),(56,18),(56,46),(32,59),(8,46),(8,18)),L((8,18),(32,31),(56,18)),L((32,31),(32,59)),fill=aus([O],3.5),dots=[(32,31,6)],w=4)
def stil(n,modus):
    i=Flat(n) # Körper mit runder Vorderkante, von schräg oben
    if modus=='scharf': [i.b(d) for d in aus([O])]; i.b('M8 23L24 32Q29 35 29 40L29 57L8 45Z'); i.b('M56 23L40 32Q35 35 35 40L35 57L56 45Z')
    else:
        i.s('M32 6L56 19L56 45L32 58L8 45L8 19Z',4); i.s('M8 19L24 28Q32 32.5 40 28L56 19',4)
        if modus=='sichtbar': i.s(L((25,30),(25,53)),3); i.s(L((39,30),(39,53)),3)
        else: [i.s(L((x,y),(x,y+3)),3) for x in(25,39) for y in(31,40,49)]
    i.recenter(); i.write('flat'); done.append('flat/'+n)
stil('style_sharp_edges','scharf'); stil('style_visible_tangents','sichtbar'); stil('style_faint_tangents','schwach')
F('weld_both_sides',L((5,32),(59,32)),fill=['M17 32Q32 14 47 32Q32 50 17 32Z'],w=4.6)
for k,g,top,hw in (('butt','v',18,15),('edge','edge',18,14),('plug','plug',26,15),('fillet','fillet',0,0)): # Zeichen steht wieder auf der Linie
    base=glyph(g,32,54,28); c0=20
    cont={'none':[],'flat':[L((32-hw,top-6),(32+hw,top-6))],'convex':[ellarc(32,top-3,hw,9,180,360)],'concave':[ellarc(32,top-13,hw,8,180,0)],
          'blended':['M%s %sQ%s %s %s %s'%tuple(map(f,(32-hw-5,top-3,32-hw+4,top-4,32-hw+7,top-13))),'M%s %sQ%s %s %s %s'%tuple(map(f,(32+hw+5,top-3,32+hw-4,top-4,32+hw-7,top-13)))]}
    if k=='fillet': cont={'none':[],'flat':[L((30,17),(56,42))],'convex':['M29 19A22 22 0 0 1 54 44'],'concave':['M33 13A29 29 0 0 0 59 41'],'blended':['M26 13Q29 20 37 21','M47 33Q49 41 57 43']}
    for c,ds in cont.items():
        if (k=='edge' and c in('concave','blended')) or (k=='plug' and c=='blended'): continue
        F('weld_contour_%s_%s'%(k,c),L((6,54),(58,54)),*base,*ds,w=4.4)
kf=glyph('fillet',30,50,24)
F('weld_face_standard',L((6,50),(58,50)),*kf,w=4.6)
F('weld_face_flat',L((6,50),(58,50)),*kf,L((14,16),(50,16)),w=4.6)
F('weld_face_convex',L((6,50),(58,50)),*kf,ellarc(32,21,18,10,180,360),w=4.6)
F('weld_face_concave',L((6,50),(58,50)),*kf,ellarc(32,8,18,10,180,0),w=4.6)
F('weld_face_blended',L((6,50),(58,50)),*kf,'M10 20Q14 12 20 12L44 12Q50 12 54 20',w=4.6)
F('weld_corner_mitre',fill=[Pg((8,10),(54,10),(39,25),(8,25)),Pg((8,28),(23,28),(23,56),(8,56))][:0]+[Pg((25,8),(58,8),(58,23),(40,23)),Pg((8,25),(23,40),(23,58),(8,58)),Pg((8,8),(20,8),(37,25),(37,37),(8,20.5))][:2]+[Pg((8,8),(20.5,8),(35.5,23),(35.5,23),(23,23),(23,35.5),(8,20.5))])
F('weld_corner_wrap',fill=['M8 58L8 28A20 20 0 0 1 28 8L58 8L58 23L33 23A10 10 0 0 0 23 33L23 58Z'],dots=[])
F('weld_end_square',fill=[rrect(7,18,50,46,2),rrect(53,18,57,46,1)])
F('weld_end_rounded',fill=['M7 18L41 18A14 14 0 0 1 41 46L7 46Z'],w=4)
F('weld_end_tapered',fill=[Pg((7,18),(36,18),(58,27),(58,37),(36,46),(7,46))],w=4)
F('weld_extent_chain',L((5,32),(59,32)),fill=[rrect(x,y,x+18,y+17,3) for x in(10,36) for y in(8,39)],w=3.4)
F('weld_extent_staggered',L((5,32),(59,32)),fill=[rrect(5,8,22,25,3),rrect(42,8,59,25,3),rrect(23.5,39,40.5,56,3)],w=3.4)
F('weld_flag_all_around',ell(27,24,9),L((36,24),(59,24)),L((21,31),(10,48)),fill=[Pg((5,57),(7,40),(19,48))],w=4.6)
F('weld_flag_tack',L((5,44),(59,44)),fill=['M18 44Q22 27 32 27Q42 27 46 44Z'],w=4.6)
F('weld_flip_side',L((5,32),(59,32)),L((21,56),(21,16)),L((43,8),(43,48)),fill=[Pg((21,5),(11,20),(31,20)),Pg((43,59),(33,44),(53,44))])
F('weld_show_passes',fill=[rrect(22,10,42,20,5),rrect(14,27,50,37,5),rrect(6,44,58,54,5)])
F('weld_show_penetration',L((5,30),(59,30)),fill=['M16 30Q21 13 32 13Q43 13 48 30Z'],dots=[(19,38,2.6),(45,38,2.6),(25,46,2.6),(39,46,2.6),(32,53,2.6)],w=4.6)
F('weld_show_section',Pg((14,6),(14,40),(50,40)),L((14,54),(50,54)),L((14,49),(14,59)),L((50,49),(50,59)),w=4.4)
F('weld_side_arrow',L((5,40),(59,40)),*glyph('fillet',32,40,28),*[L((x,52),(x+7,52)) for x in(6,21,36,51)],w=4.4)
F('weld_side_other',L((5,24),(59,24)),*glyph('fillet',32,36,24,1),*[L((x,36),(x+7,36)) for x in(5,52)],L((14,36),(50,36)),w=4.4)
F('weld_side_both',L((5,32),(59,32)),*glyph('fillet',30,32,24),*glyph('fillet',30,32,24,1),w=4.4)
F('weld_tint_concave',L((5,24),(18,24)),L((46,24),(59,24)),fill=['M18 22Q32 31 46 22Q45 46 32 46Q19 46 18 22Z'],w=5)
F('window_other','M36 13L12 13A5 5 0 0 0 7 18L7 50A5 5 0 0 0 12 55L48 55A5 5 0 0 0 53 50L53 36',L((30,35),(54,11)),fill=[Pg((60,5),(59,25),(40,6))])
F('window_here',rrect(7,10,57,54,5),L((7,23),(57,23)),dots=[(47,16.6,2.4)])
for n in('window_here','window_other'):
    i=Flat(n)
    if n=='window_here': i.s(rrect(6,9,58,55,5),6.4); i.s(L((6,25),(58,25)),6.4)
    else: i.s('M32 11L6 11L6 54L51 54L51 38',6.4); i.s(L((29,35),(48,16)),6.4); i.b(Pg((57,6.5),(55.5,26),(37.5,8)))
    i.write('small')
# ---------- farbige Symbole ----------
def glatt(d): # T (glatte Fortsetzung) als Q schreiben, weil lib nur M L C Q A Z kennt
    out=''; c=(0,0)
    for k,a in re.findall(r'([MLQAZT])([^MLQAZT]*)',d):
        v=[float(x) for x in a.split()]
        if k=='T': n=(2*x-c[0],2*y-c[1]); out+='Q%s %s %s %s'%tuple(map(f,(*n,*v))); c=n; x,y=v
        elif k=='Z': out+='Z'
        else:
            out+=k+a; x,y=v[-2:]; c=tuple(v[:2]) if k=='Q' else (x,y)
    return out
def wf(i,x,y,a,c=(P1,P2,P3)): # Würfel um den Mittelpunkt (x, y), halbe Kante a
    p=Iso(1,x,y+a); p.box(i,-a,-a,0,a,a,2*a,c); return p
def zeiger(i,x,y,k=1.0):
    d=poly([(x+k*a,y+k*b) for a,b in((0,0),(0,25),(6.5,19.5),(11,29),(16.5,26.5),(12,17.5),(20,17))]); i.stroke(d,GAP,6); i.stroke(d,INK,2.55,fill=P1)
def plus(i,x,y,r=11): i.dot(x,y,r+2.4,GAP); i.dot(x,y,r,A3); i.stroke(L((x-5,y),(x+5,y)),GAP,3.2); i.stroke(L((x,y-5),(x,y+5)),GAP,3.2)
def steg(i,d,w=AW,c=A3): i.stroke(d,GAP,w+3.4); i.stroke(d,c,w)
def strich(i,d,w=2.55,dash='4 4.4',c=A3,fill=None): # gestrichelt in Blau
    i.els.append('<path d="%s" fill="%s" stroke="%s" stroke-width="%s" stroke-linejoin="round" stroke-linecap="round" stroke-dasharray="%s"/>'%(d,fill or 'none',c,f(w),dash))
@model('airfoil')
def _(i): i.stroke('M5 47C3 37 27 21 59 15C51 30 30 48 15 51C10 52 6 51 5 47Z',A3,AW,fill=A1)
@model('c_group')
def _(i): [i.stroke(L((x,y+12*b),(x,y),(x+12*a,y)),GUIDE,4) for x,a in((7,1),(57,-1)) for y,b in((7,1),(57,-1))]; i.stroke(Pg((16,20),(48,20),(42,44),(22,44)),A3,AW); i.dot(32,32,4,INK)
@model('c_horizontal')
def _(i): i.stroke(L((8,32),(56,32)),A3,AW); i.dot(8,32,4,A3); i.dot(56,32,4,A3)
@model('c_vertical')
def _(i): i.stroke(L((32,8),(32,56)),A3,AW); i.dot(32,8,4,A3); i.dot(32,56,4,A3)
@model('c_pierce')
def _(i): i.stroke('M20 6Q29 30 43 58',INK,AW); i.stroke(L((6,36),(58,30)),INK,AW); i.dot(32,33,9.5,GAP); i.dot(32,33,6.8,A3)
def punkt(i,x,y): i.dot(x,y,7,GAP); i.dot(x,y,4.6,A3)
@model('circle')
def _(i): i.stroke(ell(32,33,24),A3,AW,fill=A1); steg(i,L((32,33),(51,18)),3); punkt(i,32,33); punkt(i,51,18)
@model('circle2')
def _(i): i.stroke(ell(32,32,24),A3,AW,fill=A1); steg(i,L((12.5,46),(51.5,18)),3); punkt(i,12.5,46); punkt(i,51.5,18)
def stern(x,y,r,k=.3): return poly([(x+r*(1 if j%2==0 else k)*math.sin(j*math.pi/4),y-r*(1 if j%2==0 else k)*math.cos(j*math.pi/4)) for j in range(8)])
@model('collision_auto')
def _(i): wf(i,26,38,12); d=stern(48,17,15,.32); i.stroke(d,GAP,6); i.stroke(d,A3,2.55,fill=A1)
@model('constrain')
def _(i): wf(i,25,45,8.2,(A1,P2,P3)); wf(i,44,19,8.2); i.stroke(L((21,6),(21,20)),GAP,8); arrow(i,(21,5),(21,28),gap=1.4)
@model('constraint_angle')
def _(i):
    p=Iso(1.12,32,46); p.box(i,-14,-14,0,14,14,4); i.stroke(p.poly((-14,-14,4),(14,-14,4),(14,0,28),(-14,0,28)),INK,OW,fill=P2)
    a=[p.p(14,-14+22*math.cos(t),4+22*math.sin(t)) for t in(0.05,.25,.45,.65,.85,.98)]; i.stroke(poly(a,False),GAP,AW+3.4); i.stroke(poly(a,False),A3,AW)
@model('constraint_concentric')
def _(i): cylinder(i,32,42,23,8); cylinder(i,32,16,9.5,24); steg(i,L((32,4),(32,60)),3.4)
@model('constraint_distance')
def _(i):
    p=Iso(1.0,35,42); p.box(i,-15,-15,0,15,15,4); p.box(i,-6,-6,4,6,6,17); i.stroke(L((9,20),(9,46)),GAP,8); i.stroke(L((9,22),(9,44)),A3,3.4); [i.fill(d,A3) for d in(Pg((9,12),(3.6,22),(14.4,22)),Pg((9,54),(3.6,44),(14.4,44)))]
@model('constraint_flush')
def _(i):
    p=Iso(1.08,33,44); p.box(i,-15,-14,0,15,0,17,(A1,P2,P3)); p.box(i,-15,0,-4,15,13,17,(A1,P2,P3)); q=[p.p(-15,y,17) for y in(-16,15)]; steg(i,poly(q,False),AW+1)
@model('constraint_insert')
def _(i): cylinder(i,32,44,21,6); i.stroke(ell(32,44,9.5,5),INK,OW,fill=INK); cylinder(i,32,24,6.8,13); arrow(i,(32,5),(32,25),gap=1.4)
@model('constraint_mate')
def _(i):
    p=Iso(1.12,32,42); p.box(i,-15,-15,0,15,15,5); i.stroke(p.poly((-10,-10,5),(10,-10,5),(10,10,5),(-10,10,5)),A3,2.55,fill=A2); p.box(i,-8,-8,5,8,8,20)
@model('constraint_point_on_axis')
def _(i): cylinder(i,32,37,12,17); i.stroke(L((32,6),(32,37)),GAP,6); i.stroke(L((32,5),(32,37)),A3,2.8); i.dot(32,14,7.6,GAP); i.dot(32,14,5.4,A3)
@model('constraint_tangent')
def _(i): p=Iso(1.0,26,40); p.box(i,-15,-4,-6,15,2,24); cylinder(i,43,14,10.5,32); steg(i,L((32.5,17),(32.5,47)),3.4)
def zwei(i,innen=True): wf(i,17,32,7.6,(P1,P2,A2 if innen else P3)); wf(i,47,32,7.6,(P1,A2 if innen else P2,P3))
@model('contact_sets')
def _(i): zwei(i)
i=Icon('contact_new'); wf(i,17,27,7.6,(P1,P2,A2)); wf(i,47,27,7.6,(P1,A2,P3)); plus(i,49,48,10); i.write('model'); done.append('model/contact_new')
@model('contact_off')
def _(i): zwei(i,False); steg(i,L((13,55),(51,9)),AW+.6)
@model('contact_all')
def _(i): wf(i,16.5,42,8,(A1,P2,A2)); wf(i,47.5,42,8,(A1,A2,P3)); wf(i,32,21,8)
@model('dogbone')
def _(i):
    p=grey_cube(i,54); a,z,t=12,24,9; k=lambda x,y,h=z:p.p(x,y,h)
    i.fill(poly([k(-5,-5),k(a,-5),k(a,a),k(-5,a)]),P3); i.fill(poly([k(-5,-5),k(a,-5),k(a,-5,z-t),k(-5,-5,z-t)]),A2); i.fill(poly([k(-5,-5),k(-5,a),k(-5,a,z-t),k(-5,-5,z-t)]),A3)
    i.stroke(poly([k(-5,-5,z-t),k(a,-5,z-t),k(a,a,z-t),k(-5,a,z-t)]),INK,OW,fill=P1)
    i.stroke(poly([k(-5,a),k(-5,-5),k(a,-5)],False),INK,OW); i.stroke(poly([k(-5,a),k(-5,a,z-t)],False),INK,OW); i.stroke(poly([k(a,-5),k(a,-5,z-t)],False),INK,OW)
    x,y=k(-5,-5); y2=k(-5,-5,z-t)[1]; d='M%s %sA6 3.5 0 0 1 %s %sL%s %sA6 3.5 0 0 1 %s %sZ'%tuple(map(f,(x-6,y+2,x+6,y+2,x+6,y2+2,x-6,y2+2))); i.stroke(d,INK,OW,fill=A2)
    i.fill(poly([k(a,a),k(-5,a),k(-5,a,z-t),k(a,a,z-t)]),GAP); i.fill(poly([k(a,a),k(a,-5),k(a,-5,z-t),k(a,a,z-t)]),GAP)
    i.fill(poly([k(-5,-5,z-t),k(a,-5,z-t),k(a,a,z-t),k(-5,a,z-t)]),P1); i.stroke(poly([k(-5,a,z-t),k(a,a,z-t),k(a,-5,z-t),k(-5,-5,z-t),k(-5,a,z-t)],False),INK,OW); i.stroke(d,INK,OW,fill=A2)
    i.stroke(poly([k(-5,a),k(-5,a,z-t)],False),INK,OW); i.stroke(poly([k(a,-5),k(a,-5,z-t)],False),INK,OW)
@model('dome')
def _(i):
    p=Iso(1.12,32,44); p.box(i,-16,-16,0,16,16,2.5); i.stroke('M12 41A20 22 0 0 1 52 41A20 11 0 0 1 12 41Z',INK,OW,fill=A2); i.fill('M35 20.500A20 22 0 0 1 50.6 41A18.600 9.600 0 0 1 38 50.300C43 40 41 28 35 20.500Z',A3); i.stroke('M12 41A20 22 0 0 1 52 41A20 11 0 0 1 12 41Z',INK,OW)
@model('drawing_centre_line')
def _(i): [i.stroke(ell(x,32,10.5),INK,OW,fill=P1) for x in(18,46)]; strich(i,L((3,32),(61,32)),3,'9 4 1 4'); [i.stroke(L((x,17),(x,47)),A3,2.2) for x in(18,46)]
@model('end_cap')
def _(i): p=Iso(1.05,26,34); p.box(i,-20,-7,0,12,7,14); p.box(i,13,-5,2,19,5,12,(A1,A2,A3))
def rohrkappe(n,innen):
    @model(n)
    def _(i):
        p=Iso(1.0,24,51); h=22 if innen else 30; p.box(i,-10,-10,0,10,10,h)
        if innen: p.box(i,-5.5,-5.5,h,5.5,5.5,h+8,(A1,A2,A3)); strich(i,p.poly((-10,10,h),(-10,10,h+12),(-10,-10,h+12),(10,-10,h+12),(10,-10,h))[:-1],2.55); arrow(i,(53,12),(53,37))
        else: p.box(i,-10,-10,h,10,10,h+6,(A1,A2,A3)); arrow(i,(53,38),(53,12))
rohrkappe('end_cap_inward',1); rohrkappe('end_cap_outward',0)
@model('end_plate')
def _(i):
    p=Iso(1.0,32,42); p.box(i,-17,-17,0,17,17,4,(P1,P2,P3)); [i.stroke(ell(*p.p(x,y,4),2.6,1.6),INK,2.2,fill=INK) for x,y in((-12,12),(12,12),(12,-12),(-12,-12))]
    g=[(-6,6),(6,6),(6,-6)]; b=lambda x,y,z:p.p(x+z*.35,y-z*.35,z); lo=[b(x,y,4) for x,y in g]; hi=[b(x,y,26) for x,y in g]; te=b(-6,-6,26)
    i.stroke(poly([lo[0],lo[1],hi[1],hi[0]]),INK,OW,fill=P2); i.stroke(poly([lo[1],lo[2],hi[2],hi[1]]),INK,OW,fill=P3); i.stroke(poly([hi[0],hi[1],hi[2],te]),INK,OW,fill=A2)
@model('extend')
def _(i): i.stroke(L((55,6),(55,58)),GUIDE,AW+1); i.stroke(L((5,32),(20,32)),A3,AW); strich(i,L((27,32),(38,32)),AW,'2 6'); i.fill(Pg((51,32),(38,24),(38,40)),A3); punkt(i,20,32)
@model('extend_law')
def _(i): i.stroke(L((5,44),(29,44)),GUIDE,AW+.6); i.stroke(L((37,44),(60,44)),GUIDE,2.6,dash='1 5.5'); arrow(i,(29,44),(55,17),length=12,width=12); i.stroke(ellarc(29,44,19,19,-40,-4),GUIDE,2.55)
@model('face_offset_curve')
def _(i):
    i.stroke(glatt('M14 7Q26 20 36 13T58 16L52 31Q40 24 30 29T6 24Z'),INK,OW,fill=P1); i.stroke(glatt('M15 17Q25 24 34 20.500T50 22'),A3,AW)
    i.stroke(Pg((14,37),(58,45),(50,58),(6,49)),INK,OW,fill=P1); i.stroke(L((15,46),(49,52)),GUIDE,3)
@model('frame_cope')
def _(i): i.stroke('M10 26L10 50A22 9 0 0 0 54 50L54 26Q54 14 48 6Q34 8 10 26Z',INK,OW,fill=P2); i.stroke('M10 26Q34 8 48 6Q54 14 54 26C50 44 18 46 10 26Z',INK,OW,fill=P1); i.stroke('M20 26Q34 17 43 15Q46 20 45 26C40 34 25 35 20 26Z',INK,2.2,fill=P3); steg(i,'M10 26C18 46 50 44 54 26',AW)
@model('frame_plate')
def _(i):
    p=Iso().fit([(x,y,z) for x in(-15,15) for y in(-15,15) for z in(0,4)],54,54); p.box(i,-15,-15,0,15,15,4,(A1,P2,P3)); [i.fill(ell(*p.p(x,y,4),4,2.4),INK) for x in(-9.5,9.5) for y in(-9.5,9.5)]
def knotenlage(n,x):
    @model(n)
    def _(i): i.stroke(rrect(x,12,x+24,52,1.5),A3,AW,fill=A1); i.stroke(L((32,3),(32,61)),GUIDE,3,dash='6 5')
knotenlage('gusset_side_center',20); knotenlage('gusset_side_negative',7); knotenlage('gusset_side_positive',33)
@model('interference')
def _(i): p=Iso(1.12,32,46); p.box(i,-16,-10,0,6,10,20); p.box(i,-5,-9,4,6,9,20,(A1,A2,A3)); p.box(i,6,-9,4,17,9,20)
@model('jog')
def _(i): i.stroke(L((37,48),(60,48)),GUIDE,2.55,dash='1 5'); q=L((9,46),(22,46),(32,20),(55,20)); i.stroke(q,INK,14); i.stroke(q,P1,9); i.stroke(L((23.5,42),(30.5,24)),A2,9)
def ordner2(i): eb(i,'M7 50L7 15Q7 11 11 11L23 11L29 17L53 17Q57 17 57 21L57 50Z',P3); eb(i,rrect(5,24,59,55,4),P1)
@model('joint_folder')
def _(i): ordner2(i); wf(i,24,43,5.2); wf(i,40,35,5.2,(A1,A2,A3)); steg(i,L((29,38),(35,41)),2.4)
@model('midsurface')
def _(i): p=Iso(1.12,32,48); p.box(i,-15,-15,0,15,15,4); i.stroke(p.poly((-15,-15,10.5),(15,-15,10.5),(15,15,10.5),(-15,15,10.5)),A3,2.8,fill=A1); p.box(i,-15,-15,17,15,15,21)
@model('overhang_analysis')
def _(i): eb(i,Pg((10,8),(56,8),(56,22),(29,39),(29,56),(10,56)),P1); i.stroke(L((56,22),(29,39)),A3,AW+1.4); i.stroke(L((4,59),(60,59)),GUIDE,3); i.stroke(L((46,53),(46,39)),INK,3); i.stroke(L((40,44),(46,38),(52,44)),INK,3)
@model('plane_auto')
def _(i): i.stroke(Pg((4,26),(30,9),(60,24),(34,42)),A3,2.8,fill=A1); punkt(i,31,25); zeiger(i,33,28)
@model('plane_square_to_line')
def _(i): strich(i,Pg((6,46),(27,33),(58,44),(36,59)),2.8,'1 4.6',fill=A1); i.stroke(L((32,45),(32,5)),INK,AW); i.stroke(L((32,36),(40,39),(40,47)),INK,2.55); i.dot(32,46,4.2,INK)
@model('rect_edge_center')
def _(i): i.stroke(rrect(9,14,55,52,1),A3,AW,fill=A1); punkt(i,9,33); punkt(i,55,14)
@model('revert')
def _(i): wf(i,24,42,11); d='M52 55C56 30 44 16 21 16'; i.stroke(d,GAP,8); i.stroke(d,A3,AW+.6); i.fill(Pg((7,16),(23,6),(23,26)),A3)
@model('rotate_member')
def _(i):
    p=Iso(1.0,25,36); p.box(i,-19,-8,0,14,8,16); x,y=p.p(14,0,8); d=ellarc(x,y,8,14,-60,200); steg(i,d,AW); i.fill(Pg((x+14,y-9),(x+1,y-18),(x-1,y-5)),A3)
@model('section')
def _(i): p=Iso(1.08,27,45); p.box(i,-12,-14,0,8,14,27,(P1,P2,A2)); i.stroke(poly([p.p(12,-14,27),p.p(18,-14,27),p.p(18,-14,0),p.p(18,14,0),p.p(12,14,0)],False),GUIDE,2.6,dash='1 4.8')
@model('select')
def _(i): wf(i,25,24,12.5,(A1,A2,A3)); zeiger(i,32,28)
@model('shaft_spline')
def _(i):
    cylinder(i,32,34,20,16,top=False); q=[]
    for k in range(6):
        a=math.pi*(2*k+1)/6
        for da,r in((-.3,.76),(-.2,1),(.2,1),(.3,.76)): q.append((32+22*r*math.cos(a+da),17+11.8*r*math.sin(a+da)))
    i.stroke('M12 34A20 11.5 0 0 0 52 34L52 34A20 11.5 0 0 0 12 34Z',INK,OW,fill=P1)
    for x0,x1,c in((10,18,A2),(27,37,A2),(46,54,A3)):
        o=lambda x:17+11.8*math.sqrt(max(0,1-((x-32)/22)**2)); i.stroke(Pg((x0,o(x0)),(x1,o(x1)),(x1,o(x1)+20),(x0,o(x0)+20)),INK,OW,fill=c)
    for x0,x1,c in((18,27,P2),(37,46,P3)): i.stroke(Pg((x0,24),(x1,24),(x1,42.5),(x0,42.5)),INK,2.2,fill=c)
    i.stroke(poly(q),INK,OW,fill=P1)
@model('sketch3d')
def _(i): i.stroke(Pg((5,44),(33,30),(60,44),(32,59)),GUIDE,2.8,dash='1 5'); d=L((15,44),(33,52),(33,20),(53,9)); steg(i,d,AW); punkt(i,15,44); punkt(i,53,9)
@model('timeline_1d')
def _(i): [i.fill(rrect(x,25.500,x+12.6,38.500,1.5),A2 if x==33.400 else INK) for x in(3,18.200,33.400,48.600)]
@model('timeline_2d')
def _(i): [i.dot(x,y,3,GUIDE) for x,y in((32,11),(11,32),(53,53),(11,53),(53,32))]; [i.fill(rrect(x-7,y-7,x+7,y+7,1.5),c) for x,y,c in((11,11,INK),(53,11,INK),(32,32,A2),(32,53,INK))]
@model('trim')
def _(i): [i.stroke(L((x,5),(x,59)),GUIDE,AW) for x in(17,48)]; i.stroke(L((23,20),(43,20)),GUIDE,2.55,dash='3 4.5'); i.stroke(L((4,20),(17,20)),A3,AW); i.stroke(L((48,20),(60,20)),A3,AW); zeiger(i,30,24)
@model('tspline')
def _(i):
    g=[(8,20),(24,8),(41,10),(57,22)]; i.stroke(L(*g),GUIDE,2.4,dash='4 4.5'); i.stroke('M5 42C18 26 26 26 36 32C44 37 48 38 59 33L48 55C38 60 34 56 27 51C19 46 14 50 5 42Z',A3,AW,fill=A1); [i.dot(x,y,4.3,A3) for x,y in g]
def feld(i,x0,y0,x1,y1,c): eb(i,Pg((x0,y0),(x1,y0),(x1,y1),(x0,y1)),c)
@model('tspline_split')
def _(i): feld(i,6,6,27,27,P1); feld(i,37,6,58,27,P2); feld(i,6,37,27,58,P2); feld(i,37,37,58,58,P1); i.stroke(L((32,4),(32,60)),A3,AW); i.stroke(L((4,32),(60,32)),A3,AW)
@model('tspline_split_crosswise')
def _(i): feld(i,6,9,26,55,P1); feld(i,38,9,58,55,P2); i.stroke(L((32,5),(32,59)),A3,AW)
@model('tspline_split_lengthwise')
def _(i): feld(i,6,9,58,26,P1); feld(i,6,38,58,55,P2); i.stroke(L((3,32),(61,32)),A3,AW)
@model('tspline_merge')
def _(i): feld(i,6,6,32,32,P1); feld(i,32,6,58,32,P2); feld(i,6,32,32,58,P2); feld(i,32,32,58,58,P1); [i.stroke(L((26,y),(38,y)),A3,AW) for y in(13,22,42,51)]; [i.stroke(L((x,26),(x,38)),A3,AW) for x in(13,22,42,51)]
def ansicht2(n,rand,weg_):
    @model('view_'+n)
    def _(i):
        p=Iso(.98,32,42); a=11; z=22; g=7; S={'back':((-a,-a-g,0),(a,-a-g,0),(a,-a-g,z),(-a,-a-g,z)),'left':((-a-g,-a,0),(-a-g,a,0),(-a-g,a,z),(-a-g,-a,z)),'bottom':((-a,-a,-g),(a,-a,-g),(a,a,-g),(-a,a,-g))}
        i.stroke(p.poly(*S[n]),INK,OW,fill=A2); p.box(i,-a,-a,0,a,a,z)
ansicht2('back',0,0); ansicht2('left',0,0); ansicht2('bottom',0,0)
@model('view_iso')
def _(i):
    p=Iso(1,32,43.500); a,g=11,3.200
    i.stroke(p.poly((-a,-a,2*a+g),(a,-a,2*a+g),(a,a,2*a+g),(-a,a,2*a+g)),INK,OW,fill=A1); i.stroke(p.poly((-a,a+g,0),(a,a+g,0),(a,a+g,2*a),(-a,a+g,2*a)),INK,OW,fill=A2); i.stroke(p.poly((a+g,-a,0),(a+g,a,0),(a+g,a,2*a),(a+g,-a,2*a)),INK,OW,fill=A3)
@model('wedge')
def _(i):
    p=Iso(1.12,32,40); i.stroke(p.poly((-14,10,0),(14,10,0),(-14,10,22)),INK,OW,fill=A2); i.stroke(p.poly((-14,-10,22),(-14,10,22),(14,10,0),(14,-10,0)),INK,OW,fill=A1)
# ---------- Schweißen ----------
def stoss(i,k=1.12,ox=32,oy=42): # T-Stoß schräg von oben, Naht in der Kehle
    p=Iso(k,ox,oy); p.box(i,-15,-13,0,15,14,3); p.box(i,-15,-13,3,15,-8,22)
    i.stroke(p.poly((-15,-8,11),(15,-8,11),(15,1,3),(-15,1,3)),INK,OW,fill=A2); i.stroke(p.poly((15,-8,11),(15,-8,3),(15,1,3)),INK,OW,fill=A3); return p
@model('weld')
def _(i): stoss(i)
@model('weld_new_bead')
def _(i): stoss(i,.98,28,38); plus(i,49,48)
@model('weld_check')
def _(i): stoss(i,1.08,30,40); steg(i,L((43,42),(56,56)),6.5,INK); i.stroke(L((44,43),(56,56)),P1,2.6); i.stroke(ell(33,31,13.5),GAP,8); i.stroke(ell(33,31,13.5),INK,OW+.4,fill=P1); i.stroke(Pg((21.500,27),(44.500,35),(42.500,40),(22,34)),A2,1,fill=A2); i.stroke(ell(33,31,13.5),INK,OW+.4)
@model('weld_convert')
def _(i): i.stroke(L((4,10),(31,10)),INK,AW); i.stroke(Pg((12,10),(24,10),(12,22)),A3,2.8,fill=A1); stoss(i,.74,41,49); d='M32 18Q45 18 47 27'; steg(i,d,AW); i.fill(Pg((48,37),(40.500,26),(54,25)),A3)
def fahne(i,x,y,k=1.0,c=INK): i.stroke(L((x,y+22*k),(x+9*k,y),(x+36*k,y)),c,OW); i.fill(Pg((x-3*k,y+27*k),(x-1.500*k,y+15*k),(x+6.500*k,y+18.500*k)),c); i.stroke(Pg((x+18*k,y),(x+30*k,y),(x+18*k,y+12*k)),INK if c==INK and k<1 else A3,2.55,fill=A2)
@model('weld_define')
def _(i): [eb(i,rrect(x,6,x+15,22,3),P3) for x in(25,41)]; eb(i,'M7 11Q7 7 11 7L22 7Q25 7 25 10L25 15L53 15Q57 15 57 19L57 53Q57 57 53 57L11 57Q7 57 7 53Z',P1); fahne(i,16,29,.94)
@model('weld_folder')
def _(i): ordner2(i); i.stroke(Pg((24,31),(24,48),(42,48)),INK,OW,fill=A2)
@model('weld_folder_tack')
def _(i): ordner2(i); i.stroke('M20 47Q23 32 32 32Q41 32 44 47Z',INK,OW,fill=A2)
@model('weld_symbol')
def _(i): i.stroke(L((8,50),(19,22),(47,22)),INK,AW); i.stroke(L((57,12),(47,22),(57,32)),INK,AW); i.fill(Pg((4,60),(4,44),(15,49)),INK); i.stroke(Pg((26,22),(41,22),(26,37)),A3,3,fill=A1)
@model('weld_state_clash')
def _(i): feld(i,6,6,40,40,P1); feld(i,25,24,59,58,P2); feld(i,25,24,40,40,A2)
@model('weld_state_lost_reference')
def _(i): i.stroke(L((26,38),(38,26)),GUIDE,3.4,dash='3 5'); [i.stroke(ell(x,y,11),A3,AW+.8,fill=A1) for x,y in((17,47),(47,17))]
@model('weld_state_no_mass')
def _(i): i.stroke(ell(32,12,7),GUIDE,3.6); i.stroke(Pg((19,25),(45,25),(57,57),(7,57)),GUIDE,3.8,dash='7 5.5')
@model('weld_state_tight')
def _(i): feld(i,5,7,59,22,P2); feld(i,5,42,59,57,P2); i.stroke('M13 22L51 22Q30 32 51 42L13 42Q34 32 13 22Z',INK,OW,fill=A2)
def nut2(n,l,r=None):
    r=r or spiegel(l); a,b=14,51; nut(n,Pg((5,a),*l,(5,b)),Pg((59,a),*r,(59,b)),Pg(*l,*reversed(r)))
o,u=14,51
nut2('square',[(28,o),(28,u)]); nut2('v',[(14,o),(30,u)]); nut2('y',[(14,o),(29,34),(29,u)]); nut2('x',[(16,o),(29,32.5),(16,u)])
G_=[(33,o),(33,u)]
G=[(35,o),(35,u)]; nut2('bevel',[(15,o),(32,u)],G); nut2('hy',[(15,o),(31,37),(31,u)],G); nut2('k',[(17,o),(31,32.5),(17,u)],G)
bg=lambda x0,x1,y1,k=8:[(x0+(x1-x0)*(1-math.cos(t*math.pi/2/k)),o+(y1-o)*math.sin(t*math.pi/2/k)) for t in range(k+1)]
nut2('u',bg(16,30,43)+[(30,u)]); nut2('j',bg(15,32,43)+[(32,u)],G)
@model('weld_backing_run')
def _(i): i.stroke('M20 48A12 10 0 0 0 44 48Z',INK,OW,fill=A2); l=[(14,11),(29,48)]; eb(i,Pg((5,11),*l,(5,48)),P2); eb(i,Pg((59,11),*spiegel(l),(59,48)),P2); i.stroke(Pg(*l,*reversed(spiegel(l))),INK,OW,fill=A2)
def bl(i,*q): [feld(i,*r,P2) for r in q]
def naht(i,d): i.stroke(d,INK,OW,fill=A2)
def tstoss(i,x=26,y=43,h=10,breit=12): bl(i,(5,y,59,y+h),(x,6,x+breit,y))
def ueber(i): bl(i,(4,20,43,32),(21,32,60,44))
def a_(i): bl(i,(5,37,59,52)); naht(i,'M12 37Q32 9 52 37Z')
art('bead_line',a_)
def a_(i): ueber(i); [strich(i,L(*q),3.4,'5 5') for q in(((22,17),(42,47)),((42,17),(22,47)))]
art('cold_pressure',a_)
def a_(i): bl(i,(11,8,53,32),(11,32,53,56)); strich(i,L((11,32),(53,32)),3.4,'5 5.500')
art('diffusion',a_)
def a_(i): bl(i,(5,20,28,54),(36,20,59,54)); naht(i,'M28 54L28 20L36 20L36 54Z'); naht(i,'M20 20Q32 4 44 20Z')
art('edge',a_)
def a_(i): bl(i,(5,13,59,32),(5,32,59,51)); strich(i,glatt('M7 32Q15 22 24 32T41 32T57 32'),3.4,'5 5')
art('explosion',a_)
def a_(i): tstoss(i); naht(i,Pg((26,29),(26,43),(11,43))); naht(i,Pg((38,29),(38,43),(53,43)))
art('fillet',a_)
def a_(i): eb(i,Pg((4,34),(17,34),(17,14),(27,14),(27,46),(4,46)),P2); eb(i,Pg((60,34),(47,34),(47,14),(37,14),(37,46),(60,46)),P2); naht(i,'M27 46L27 14Q32 6 37 14L37 46Z')
art('flanged_butt',a_)
def a_(i): bl(i,(5,38,34,50),(34,8,46,50)); naht(i,Pg((46,35),(46,50),(60,50)))
art('flanged_corner',a_)
def a_(i): bl(i,(4,23,29,42),(35,23,60,42)); naht(i,'M29 9L35 9Q40 32 35 55L29 55Q24 32 29 9Z')
art('friction',a_)
def a_(i): bl(i,(4,23,32,41),(32,23,60,41)); naht(i,ell(32,32,12))
art('friction_stir',a_)
def a_(i): bl(i,(5,18,44,32),(5,32,59,46)); naht(i,Pg((44,19),(44,32),(57,32))); naht(i,ell(23,32,8,5.8))
art('fusion_seam',a_)
def a_(i): naht(i,'M21 21Q32 5 43 21Z'); ueber(i); naht(i,ell(32,33,9))
art('fusion_spot',a_)
def a_(i): l=[(15,16),(31,51)]; r=spiegel(l); eb(i,Pg((4,16),*l,(4,51)),P2); eb(i,Pg((60,16),*r,(60,51)),P2); naht(i,'M15 16Q32 5 49 16L33 51L31 51Z')
art('groove',a_)
def a_(i): bl(i,(5,45,59,56)); eb(i,Pg((25,6),(39,6),(39,34),(32,45),(25,34)),P2); naht(i,Pg((25,31),(25,34),(32,45),(10,45))); naht(i,Pg((39,31),(39,34),(32,45),(54,45)))
art('groove_fillet',a_)
def a_(i): bl(i,(5,12,59,25),(5,25,59,38),(5,38,59,51)); strich(i,rrect(33,20,60,43,1),3.4,'5 5')
art('magnetic_pulse',a_)
def a_(i): naht(i,glatt('M5 33L5 21Q14 13 24 19T43 19T59 21L59 33Z')); bl(i,(5,33,59,50))
art('overlay',a_)
def a_(i): bl(i,(5,18,59,32),(5,32,59,46)); naht(i,Pg((23,18),(41,18),(41,32),(23,32)))
art('plug_slot',a_)
def a_(i): ueber(i); naht(i,ell(32,32,6.4,11))
art('projection',a_)
def a_(i): ueber(i); naht(i,ell(32,32,19,7))
art('resistance_seam',a_)
def a_(i): bl(i,(5,46,59,57),(26,6,38,40)); naht(i,Pg((26,29),(26,40),(38,40),(38,29),(54,46),(10,46)))
art('root_gap',a_)
def a_(i): bl(i,(5,42,33,53),(42,8,53,53)); naht(i,Pg((33,42),(42,42),(42,53),(33,53)))
art('seam_only',a_)
def a_(i): eb(i,Pg((5,42),(30,42),(42,42),(42,8),(54,8),(54,54),(5,54)),P2); naht(i,'M25 42Q41 42 42 22L42 42Z')
art('sheet_rip',a_)
def a_(i): ueber(i); naht(i,ell(32,32,9.5))
art('spot',a_)
def a_(i): ueber(i); naht(i,Pg((28.500,17),(35.500,17),(35.500,44),(28.500,44))); naht(i,rrect(21,9,43,17,1.5))
art('stake',a_)
def a_(i): tstoss(i,27.5,44,10,9); naht(i,Pg((27.5,33),(27.5,44),(16,44))); naht(i,Pg((36.5,33),(36.5,44),(48,44)))
art('stud',a_)
def a_(i): ueber(i); strich(i,ell(32,32,12,9),3.4,'5 5')
art('ultrasonic',a_)
@model('centerline')
def _(i): i.stroke(L((8,55),(25,38.500)),A3,AW); i.dot(32,32,3.2,A3); i.stroke(L((39,25.500),(56,9)),A3,AW)
@model('merge_lines')
def _(i): i.stroke(L((5,21),(59,21)),GUIDE,AW); i.dot(32,21,7,GAP); i.dot(32,21,4.6,GUIDE); i.stroke(L((7,44),(57,44)),A3,AW); i.dot(7,44,4.6,A3); i.dot(57,44,4.6,A3)
@model('eraser')
def _(i): i.stroke(Pg((21,55),(6,40),(17,29),(32,44)),INK,OW,fill=P1); i.stroke(Pg((17,29),(37,9),(52,24),(32,44)),INK,OW,fill=A1); i.stroke(L((29,58),(58,58)),GUIDE,2.8)
@model('sheet_tab')
def _(i): p=Iso(1.12,30,30); p.box(i,-15,-13,0,13,13,2.6); p.box(i,13,-8,-1.500,21,4,1.100,(A1,A2,A3))
@model('update')
def _(i):
    wf(i,32,32,8.6)
    for a in(0,180):
        i.stroke(ellarc(32,32,25,25,a-62,a+48),A3,AW); t=math.radians(a-62); x,y=32+25*math.cos(t),32+25*math.sin(t); dx,dy=math.sin(t),-math.cos(t); nx,ny=math.cos(t),math.sin(t)
        i.fill(Pg((x+9*dx,y+9*dy),(x-3*dx+7*nx,y-3*dy+7*ny),(x-3*dx-7*nx,y-3*dy-7*ny)),A3)
F('briefcase','M22 18L22 11Q22 8 25 8L39 8Q42 8 42 11L42 18',fill=['M10 17L54 17Q59 17 59 22L59 33L38 33L38 30L26 30L26 33L5 33L5 22Q5 17 10 17Z','M5 37L26 37L26 41L38 41L38 37L59 37L59 51Q59 56 54 56L10 56Q5 56 5 51Z'],w=5)
def dreh(q,w=-45):
    t=math.radians(w); return [(32+(x-32)*math.cos(t)-(y-32)*math.sin(t),32+(x-32)*math.sin(t)+(y-32)*math.cos(t)) for x,y in q]
def glied(offen): # Kettenglied als Bogen, eine Seite offen
    r=12.5; a=[(17+r*math.cos(math.radians(k)),32+r*math.sin(math.radians(k))) for k in range(90,271,15)]
    return [(offen,44.5)]+a+[(offen,19.5)]
def kette(n,o,stab):
    i=Flat(n)
    for sp in(0,1):
        q=glied(o); q=[(64-x,y) for x,y in q] if sp else q
        i.s(poly(dreh(q),False),6)
    if stab: i.s(poly(dreh([(20,32),(44,32)]),False),6)
    i.recenter(); i.write('flat'); done.append('flat/'+n)
kette('link',27,1); kette('link_broken',21,0)
i=Flat('select_faces_edges'); i.b(poly([(32,4.500),(57,18),(32,31.500),(7,18)])); i.s(Pg((32,6),(56,19),(56,46),(32,59),(8,46),(8,19)),4); i.s(L((32,34),(32,58)),4); i.els.append('<circle cx="32" cy="32" r="7.5" fill="%s"/>'%GAP); i.b(ell(32,32,4.6)); i.recenter(); i.write('flat')
print(len(set(done)),'gezeichnet')
