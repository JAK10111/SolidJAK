#!/usr/bin/env python3
"""Zeichnet die Symbole von Solid JAK, die SolidCraft nur unter seiner Markenlizenz hat, neu.
Eigene Zeichnungen (JAK mit Claude), MIT OR Apache-2.0. Entstanden aus der Bedeutung des Namens,
nicht aus den Vorlagen. Aufruf: python3 solidjak_icons.py (schreibt nach design/svg)"""
import os, sys, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lib
from lib import *
from bases import grey_cube, grey_slab, cube_projection, arrow
CC='currentColor'; W=5.0
done=[]
def L(*p): return poly(p,False)
def Pg(*p): return poly(p,True)
class Flat(Icon):
    def __init__(s,n,t=None): super().__init__(n,t)
    def s(s,d,w=W): return s.stroke(d,CC,w)
    def b(s,d): return s.fill(d,CC)
    def d(s,x,y,r): return s.dot(x,y,r,CC)
def flat(n,t=None):
    def deco(fn):
        i=Flat(n,t); fn(i); i.recenter(); i.write('flat'); done.append('flat/'+n); return fn
    return deco
def model(n,t=None,mitte=True):
    def deco(fn):
        i=Icon(n,t); fn(i)
        if mitte: i.recenter()
        i.write('model'); done.append('model/'+n); return fn
    return deco
def F(n,*ds,fill=(),dots=(),w=W,t=None):
    i=Flat(n,t)
    for d in fill: i.b(d)
    for d in ds: i.s(d,w)
    for x,y,r in dots: i.d(x,y,r)
    i.recenter(); i.write('flat'); done.append('flat/'+n)

# ---------- einfarbige Knöpfe ----------
F('briefcase',rrect(7,20,57,53,5),L((23,20),(23,12),(41,12),(41,20)),L((7,34),(25,34)),L((39,34),(57,34)),rrect(26,29,38,40,2))
def hand(i,x=0): # Zeiger, der etwas zieht
    i.b(Pg((34+x,30),(34+x,58),(41+x,51),(46+x,61),(52+x,58),(47+x,48),(57+x,48)))
@flat('drag_none')
def _(i): i.s(rrect(7,7,39,39,4)); i.s(L((46,46),(58,58))); i.s(L((58,46),(46,58)))
@flat('drag_active')
def _(i): i.b(rrect(7,7,31,31,4)); hand(i)
@flat('drag_assembly')
def _(i): i.s(rrect(7,7,25,25,2)); i.s(rrect(33,7,51,21,2)); i.s(rrect(7,33,25,51,2)); hand(i)
@flat('drag_subassembly')
def _(i): i.b(rrect(6,6,24,24,2)); i.b(rrect(30,6,48,24,2)); i.s(L((6,33),(27,33)),4.25); hand(i)
@flat('drag_joint')
def _(i): i.s(ell(17,17,10)); i.s(L((26,17),(46,17))); i.d(48,17,4.5); i.s(L((17,27),(17,46))); hand(i)
F('find_kinds',L((7,12),(57,12)),L((16,29),(48,29)),L((25,46),(39,46)))
F('isolate',ell(32,32,11),L((8,19),(8,8),(19,8)),L((45,8),(56,8),(56,19)),L((56,45),(56,56),(45,56)),L((19,56),(8,56),(8,45)),dots=[(32,32,4)])
F('unisolate',L((19,8),(19,19),(8,19)),L((56,19),(45,19),(45,8)),L((45,56),(45,45),(56,45)),L((8,45),(19,45),(19,56)),dots=[(32,32,6),(32,9,3.4),(32,55,3.4),(9,32,3.4),(55,32,3.4)])
F('line_width_paper',rrect(12,5,52,59,3),L((21,20),(43,20)),fill=[rrect(20,30,44,34,1),rrect(20,41,44,49,1)],w=4.25)
F('line_width_ideal',L((7,14),(57,14)),L((7,27),(57,27)),L((7,40),(57,40)),L((7,53),(57,53)),w=3.4)
def ketten(i,g):
    i.s('M%s 22L%s 22A10 10 0 0 0 %s 42L%s 42'%(f(28-g),f(17-g),f(17-g),f(28-g)))
    i.s('M%s 22L%s 22A10 10 0 0 1 %s 42L%s 42'%(f(36+g),f(47+g),f(47+g),f(36+g)))
@flat('link')
def _(i): ketten(i,0); i.s(L((22,32),(42,32)))
@flat('link_broken')
def _(i): ketten(i,1); i.s(L((30,7),(27,14)),4.25); i.s(L((40,8),(37,14)),4.25); i.s(L((27,50),(24,57)),4.25); i.s(L((37,50),(34,56)),4.25)
R=rrect(7,10,57,54,4)
F('panel_dock_left',R,fill=[rrect(11,14,25,50,1)])
F('panel_dock_right',R,fill=[rrect(39,14,53,50,1)])
F('panel_dock_bottom',R,fill=[rrect(11,37,53,50,1)])
F('panel_float',R,fill=[rrect(20,22,44,42,2)])
F('panel_popout',L((29,11),(9,11),(9,55),(53,55),(53,35)),L((28,36),(55,9)),L((38,8),(56,8),(56,26)))
F('panel_reset_height',L((8,8),(56,8)),L((8,56),(56,56)),L((32,19),(32,45)),fill=[Pg((32,15),(23,27),(41,27)),Pg((32,49),(23,37),(41,37))])
F('prefs_pen',Pg((12,52),(15,39),(43,11),(53,21),(25,49)),L((36,18),(46,28)),w=4.6)
F('reload',ellarc(32,33,21,21,-40,250),fill=[Pg((57,6),(57,26),(37,22))])
F('reset',ellarc(34,34,20,20,-140,130),L((34,23),(34,35),(43,40)),fill=[Pg((7,8),(28,12),(11,27))])
F('review_mark','M32 59C17 42 12 35 12 25A20 20 0 0 1 52 25C52 35 47 42 32 59Z',L((32,16),(32,34)),L((23,25),(41,25)))
def rund(i): # Quader mit runder Kante, von vorn
    i.s('M8 54L8 28A18 18 0 0 1 26 10L56 10L56 54Z')
@flat('style_visible_tangents')
def _(i): rund(i); i.s(L((26,10),(26,54)),3.4)
@flat('style_faint_tangents')
def _(i): rund(i); [i.s(L((26,y),(26,y+4)),3) for y in (18,29,40)]
@flat('style_sharp_edges')
def _(i): rund(i); i.b('M12 50L12 28A14 14 0 0 1 26 14L26 50Z')
# ---------- Schweißzeichen nach ISO 2553 ----------
def glyph(k,x,y,h,s=-1):
    """Grundzeichen, steht bei (x,y) auf der Bezugslinie; s=-1 nach oben, +1 nach unten. -> Linienzüge"""
    Y=lambda v:y+s*v; a=h*0.6; sw=1 if s<0 else 0
    if k=='square': return [L((x-5,y),(x-5,Y(h))),L((x+5,y),(x+5,Y(h)))]
    if k=='v': return [L((x-a,Y(h)),(x,y),(x+a,Y(h)))]
    if k=='bevel': return [L((x-a/2,y),(x-a/2,Y(h))),L((x-a/2,y),(x+a*.8,Y(h)))]
    if k=='y': return [L((x,y),(x,Y(h*.42))),L((x-a,Y(h)),(x,Y(h*.42)),(x+a,Y(h)))]
    if k=='hy': return [L((x-a/2,y),(x-a/2,Y(h))),L((x-a/2,Y(h*.4)),(x+a*.8,Y(h)))]
    if k=='u': r=h*.5; return [L((x,y),(x,Y(h-r))),'M%s %sA%s %s 0 0 %d %s %s'%(f(x-r),f(Y(h)),f(r),f(r),1-sw,f(x+r),f(Y(h)))]
    if k=='j': r=h*.55; X=x-a/2; return [L((X,y),(X,Y(h))),'M%s %sA%s %s 0 0 %d %s %s'%(f(X),f(Y(h-r)),f(r),f(r),1-sw,f(X+r),f(Y(h)))]
    if k=='fillet': return [Pg((x-h*.45,y),(x-h*.45,Y(h)),(x+h*.55,y))]
    if k=='plug': return [L((x-a,y),(x-a,Y(h*.7)),(x+a,Y(h*.7)),(x+a,y))]
    if k=='edge': return [L((x+d,y),(x+d,Y(h))) for d in (-11,0,11)]
    if k=='flare_v': r=h*.5; return ['M%s %sA%s %s 0 0 %d %s %s'%(f(x-3-r),f(Y(h)),f(r),f(h),sw,f(x-3),f(y)),'M%s %sA%s %s 0 0 %d %s %s'%(f(x+3+r),f(Y(h)),f(r),f(h),1-sw,f(x+3),f(y))]
    if k=='flare_bevel': r=h*.6; return [L((x-7,y),(x-7,Y(h))),'M%s %sA%s %s 0 0 %d %s %s'%(f(x+1+r),f(Y(h)),f(r),f(h),1-sw,f(x+1),f(y))]
    raise KeyError(k)
def symbol(n,*ds,line=48):
    F('weld_symbol_'+n,L((6,line),(58,line)),*ds,w=4.6)
for k in ('square','v','bevel','y','hy','u','j','fillet','plug','edge','flare_v','flare_bevel'): symbol(k,*glyph(k,32,48,34))
for n,k in (('x','v'),('k','bevel'),('uu','u'),('jj','j')): symbol(n,*glyph(k,32,32,24),*glyph(k,32,32,24,1),line=32)
symbol('spot',ell(32,32,12),line=48)
symbol('seam',ell(32,30,11),L((13,25),(51,25)),L((13,35),(51,35)),line=50)
symbol('stud',ell(32,31,13),L((23,22),(41,40)),L((41,22),(23,40)),line=52)
symbol('surfacing','M10 46A11 11 0 0 1 32 46A11 11 0 0 1 54 46',line=52)
F('weld_symbol_tack',L((6,46),(25,46)),L((39,46),(58,46)),'M17 38A15 15 0 0 1 47 38',fill=['M19 40A13 13 0 0 1 45 40Z'],w=4.6)
for k,g,top,hw in (('butt','v',18,15),('edge','edge',18,14),('plug','plug',26,15),('fillet','fillet',0,0)):
    base=glyph(g,32,52,30)
    cont={'none':[], 'flat':[L((32-hw,top-7),(32+hw,top-7))],
          'convex':[ellarc(32,top-3,hw,9,180,360)], 'concave':[ellarc(32,top-13,hw,8,180,0)],
          'blended':['M%s %sQ%s %s %s %s'%tuple(map(f,(32-hw-5,top-3,32-hw+4,top-4,32-hw+7,top-13))),'M%s %sQ%s %s %s %s'%tuple(map(f,(32+hw+5,top-3,32+hw-4,top-4,32+hw-7,top-13)))]}
    if k=='fillet': # Kehlnaht: Zeichen parallel zur schrägen Seite
        cont={'none':[], 'flat':[L((29,15),(55,41))],'convex':['M27 17A23 23 0 0 1 53 43'],'concave':['M31 11A30 30 0 0 0 58 39'],
              'blended':['M24 10Q27 17 35 18','M46 31Q48 39 56 41']}
    for c,ds in cont.items():
        if k=='edge' and c in('concave','blended'): continue
        if k=='plug' and c=='blended': continue
        F('weld_contour_%s_%s'%(k,c),*base,*ds,w=4.4)
def seite(n,oben,unten):
    ds=[L((6,32),(50,32)),L((50,32),(59,50))]
    if oben: ds+=glyph('fillet',28,32,20)
    if unten: ds+=glyph('fillet',28,32,20,1)
    F('weld_side_'+n,*ds,w=4.4)
seite('arrow',0,1); seite('other',1,0); seite('both',1,1)
# T-Stoß mit Kehlnaht, Form der Oberfläche
def tstoss(i): i.s(L((8,55),(56,55)),6); i.s(L((13,8),(13,52)),6)
G={'flat':'M18 20L18 50L48 50Z','convex':'M18 20A32 32 0 0 1 48 50L18 50Z','concave':'M18 20A32 32 0 0 0 48 50L18 50Z'}
for n,d in G.items():
    i=Flat('weld_face_'+n); tstoss(i); i.b(d); i.recenter(); i.write('flat'); done.append('flat/weld_face_'+n)
@flat('weld_face_blended')
def _(i): tstoss(i); i.b('M18 14Q20 30 28 34L34 40Q38 48 54 50L18 50Z')
@flat('weld_face_standard')
def _(i): tstoss(i); i.s(L((22,24),(44,46)),4)
@flat('weld_tint_concave')
def _(i): tstoss(i); i.s('M20 20A30 30 0 0 0 48 48',4); [i.d(x,y,2.6) for x,y in((23,45),(31,45),(23,37))]
F('weld_both_sides',L((32,6),(32,44)),L((6,52),(58,52)),fill=[Pg((27,28),(27,47),(8,47)),Pg((37,28),(37,47),(56,47))],w=5)
F('weld_flip_side',L((32,8),(32,56)),fill=[Pg((26,20),(26,46),(6,46))]+[],w=4.4)
i=Flat('weld_flip_side'); i.s(L((32,8),(32,13))); i.s(L((32,22),(32,30))); i.s(L((32,39),(32,47))); i.b(Pg((25,24),(25,50),(5,50))); i.s(Pg((40,26),(40,48),(57,48)),4); i.s(ellarc(32,18,17,10,200,330),4); i.b(Pg((53,21),(50,8),(40,17))); i.recenter(); i.write('flat')
F('weld_corner_mitre',L((9,9),(9,55),(55,55)),L((9,55),(27,37)),L((27,9),(27,37),(55,37)),w=4.4)
F('weld_corner_wrap',L((9,9),(9,41)),'M9 41A14 14 0 0 0 23 55',L((23,55),(55,55)),L((27,9),(27,37),(55,37)),w=4.4)
def naht(n,ende): F('weld_end_'+n,L((40,18),(8,18),(8,46),(40,46)),*ende,fill=[rrect(15,28,37,36,3)],w=4.4)
naht('square',[L((40,18),(55,18),(55,46),(40,46))])
naht('rounded',['M40 18L42 18A14 14 0 0 1 42 46L40 46'])
naht('tapered',[L((40,18),(58,32),(40,46))])
F('weld_extent_chain',L((6,32),(58,32)),fill=[rrect(x,y,x+13,y+9,2) for x in(7,26,45) for y in(17,38)],w=4.4)
F('weld_extent_staggered',L((6,32),(58,32)),fill=[rrect(7,17,20,26,2),rrect(26,38,39,47,2),rrect(45,17,58,26,2)],w=4.4)
F('weld_flag_all_around',ell(20,40,11),L((31,40),(58,40)),L((20,29),(20,9)),w=4.6)
F('weld_flag_field',L((16,57),(16,8)),L((16,57),(56,57)),fill=[Pg((16,7),(46,17),(16,29))],w=4.6)
F('weld_flag_tack',L((6,50),(58,50)),dots=[(14,40,6),(32,40,6),(50,40,6)],w=4.6)
F('weld_show_passes','M8 18L24 52L40 52L56 18',ellarc(32,42,11,5,180,0),ellarc(32,30,17,6,180,0),L((8,18),(56,18)),w=4)
F('weld_show_penetration',L((6,20),(20,20)),L((44,20),(58,20)),L((6,54),(58,54)),L((32,42),(32,24)),fill=['M20 20L44 20Q42 38 32 45Q22 38 20 20Z'],w=4.4)
F('weld_show_section',L((10,8),(10,56)),L((54,8),(54,56)),fill=['M19 46L19 22A20 20 0 0 1 45 46Z'],w=4.4)
F('weld_tangent_chain','M7 50L22 50A14 14 0 0 0 36 36L36 28A14 14 0 0 1 50 14L57 14',dots=[(22,50,5),(36,32,5),(50,14,5)],w=4.4)
F('window_here',rrect(7,11,57,53,4),L((7,22),(57,22)),dots=[(32,38,6)])
F('window_other',L((40,42),(40,49),(8,49),(8,19),(17,19)),rrect(21,9,57,38,3),L((21,17),(57,17)))
for n in('window_here','window_other'):
    i=Flat(n)
    if n=='window_here': i.s(rrect(6,9,58,55,4),6.4); i.b(rrect(22,27,42,42,2))
    else: i.s(L((40,46),(40,54),(6,54),(6,22),(14,22)),6.4); i.s(rrect(23,10,58,40,2),6.4)
    i.recenter(); i.write('small'); done.append('small/'+n)

# ---------- zweifarbige Symbole ----------
def eb(i,d,c=P1,w=OW): i.fill(d,c); i.stroke(d,INK,w)
def blau(i,d,c=A2): i.fill(d,c); i.stroke(d,INK,OW)
@model('airfoil')
def _(i): i.stroke(L((4,38),(60,38)),GUIDE,2.2,dash='4 5'); i.stroke('M6 38C8 20 30 18 58 38C40 46 12 48 6 38Z',A3,AW,fill=A1); i.dot(20,34,3.4,INK)
@model('c_group')
def _(i): i.stroke(rrect(6,6,58,58,6),GUIDE,2.4,dash='5 5'); i.stroke(L((16,24),(32,16)),A3,AW); i.stroke(L((16,34),(32,26)),A3,AW); i.stroke(ell(41,42,8),A3,AW)
@model('c_horizontal')
def _(i): i.stroke(L((8,22),(56,22)),A3,AW); i.dot(8,22,4,A3); i.dot(56,22,4,A3); i.stroke(L((14,42),(50,42)),GUIDE,2.4,dash='4 5')
@model('c_vertical')
def _(i): i.stroke(L((42,8),(42,56)),A3,AW); i.dot(42,8,4,A3); i.dot(42,56,4,A3); i.stroke(L((22,14),(22,50)),GUIDE,2.4,dash='4 5')
@model('c_pierce')
def _(i): eb(i,Pg((6,40),(32,28),(58,40),(32,53))); i.stroke(L((32,40),(32,7)),A3,AW); i.stroke(L((32,53),(32,59)),A3,AW); i.stroke(ell(32,40,6.5,4),A3,2.55,fill=A1)
@model('collision_auto')
def _(i): eb(i,rrect(6,22,34,50,3),P1); eb(i,rrect(28,12,56,40,3),P2); blau(i,Pg((28,22),(34,22),(34,40),(28,40))); i.stroke(L((44,46),(44,58)),A3,AW); i.stroke(L((38,52),(50,52)),A3,AW)
@model('constrain')
def _(i): eb(i,rrect(6,10,28,54,3),P1); eb(i,rrect(36,10,58,54,3),P2); i.stroke(L((17,32),(47,32)),GAP,7.4); i.stroke(L((17,32),(47,32)),A3,AW); i.dot(17,32,5,A3); i.dot(47,32,5,A3)
def zwei(i,a=(6,10,26,54),b=(38,10,58,54)): eb(i,rrect(*a,2),P1); eb(i,rrect(*b,2),P2)
@model('constraint_mate')
def _(i): zwei(i); i.stroke(L((26,12),(26,52)),A3,AW); i.stroke(L((38,12),(38,52)),A3,AW)
@model('constraint_flush')
def _(i): zwei(i,(6,20,28,56),(36,20,58,42)); i.stroke(L((5,13),(59,13)),A3,AW)
@model('constraint_distance')
def _(i): zwei(i,(5,8,20,38),(44,8,59,38)); i.stroke(L((20,50),(44,50)),A3,AW); i.fill(Pg((10,50),(21,43),(21,57)),A3); i.fill(Pg((54,50),(43,43),(43,57)),A3)
@model('constraint_angle')
def _(i): eb(i,Pg((6,46),(58,46),(58,56),(6,56)),P1); eb(i,Pg((6,44),(46,8),(53,16),(18,46)),P2); i.stroke(ellarc(8,46,38,38,-38,-4),A3,AW)
@model('constraint_concentric')
def _(i): i.stroke(ell(32,32,25),INK,OW,fill=P1); i.stroke(ell(32,32,13),A3,AW,fill=A1); i.dot(32,32,3.4,A3)
@model('constraint_insert')
def _(i): eb(i,Pg((6,36),(22,36),(22,58),(6,58)),P2); eb(i,Pg((42,36),(58,36),(58,58),(42,58)),P2); blau(i,rrect(17,6,47,16,2),A1); blau(i,Pg((25,16),(39,16),(39,40),(25,40))); i.stroke(L((32,45),(32,57)),A3,2.55)
@model('constraint_point_on_axis')
def _(i): i.stroke(L((10,56),(54,8)),GUIDE,2.55,dash='7 4'); i.stroke(ell(32,32,8),A3,AW,fill=A1); i.dot(32,32,2.6,A3)
@model('constraint_tangent')
def _(i): i.stroke(ell(32,28,20),INK,OW,fill=P1); i.stroke(L((6,50.4),(58,50.4)),A3,AW); i.dot(32,48,4,A3)
@model('dogbone')
def _(i): eb(i,rrect(5,8,59,56,3),P1); d='M20 22L44 22L44 42L20 42Z'; blau(i,d,A1); [i.stroke(ell(x,y,5),A3,2.55,fill=A2) for x in(20,44) for y in(22,42)]
@model('dome')
def _(i): cylinder(i,32,34,23,14); i.stroke('M9 34A23 27 0 0 1 55 34A23 13.3 0 0 1 9 34Z',INK,OW,fill=A2); i.stroke(ellarc(32,30,13,14,195,265),A1,2.55)
def zieh(i): d=Pg((34,31),(34,57),(41,51),(45,60),(51,57),(47,48),(56,48)); i.stroke(d,GAP,6); i.fill(d,A3)
def kl(i,x,y,s,c): eb(i,rrect(x,y,x+s,y+s,2),c)
@model('drag_scope_none')
def _(i): kl(i,7,7,34,P1); i.stroke(L((44,44),(58,58)),A3,AW); i.stroke(L((58,44),(44,58)),A3,AW)
@model('drag_scope_active')
def _(i): kl(i,7,7,34,A2); zieh(i)
@model('drag_scope_assembly')
def _(i): [kl(i,x,y,17,A1) for x,y in((6,6),(30,6),(6,30))]; zieh(i)
@model('drag_scope_subassembly')
def _(i): kl(i,6,6,17,A2); kl(i,30,6,17,A2); kl(i,6,30,17,P2); zieh(i)
@model('drag_scope_joint')
def _(i): i.stroke(L((17,17),(46,17)),INK,7); i.stroke(ell(17,17,10),INK,OW,fill=A2); i.stroke(ell(47,17,6),INK,OW,fill=P1); zieh(i)
@model('drawing_centre_line')
def _(i): [i.stroke(ell(32,y,9),INK,OW,fill=P1) for y in(17,47)]; i.stroke(L((32,3),(32,26)),A3,2.55); i.dot(32,32,1.8,A3); i.stroke(L((32,38),(32,61)),A3,2.55)
def rohr(i,cap=None):
    p=Iso(1.45,32,40); p.box(i,-16,-9,0,16,9,16); return p
def kappe(n,z,tiefe):
    @model(n)
    def _(i):
        p=Iso(1.4,30,38); p.box(i,-15,-9,0,9,9,17)
        q=p.poly((9,-6,14),(9,6,14),(9,6,3),(9,-6,3)); i.stroke(q,INK,OW,fill=INK if tiefe!=0 else P2)
        if tiefe<0: x=9; p.box(i,x-.1,-5,4,x+.1,5,13,(A1,A2,A2)); return
        g=9+z; p.box(i,g,-9,0,g+3.5,9,17,(A1,A2,A3))
kappe('end_cap',5,1); kappe('end_cap_inward',0,-1); kappe('end_cap_outward',0,1)
@model('end_plate')
def _(i):
    p=Iso(1.0,32,44); p.box(i,-17,-17,0,17,17,4,(A1,A2,A3)); p.box(i,-7,-7,4,7,7,30)
    [i.stroke(ell(*p.p(x,y,4),3,1.8),INK,2.2,fill=INK) for x,y in((-13,13),(13,13),(13,-13))]
@model('frame_plate')
def _(i):
    p=grey_slab(i); [i.stroke(ell(*p.p(x,y,4),4,2.4),A3,2.55,fill=A1) for x in(-10,10) for y in(-10,10)]
@model('eraser')
def _(i): eb(i,Pg((22,56),(6,40),(34,12),(50,28)),P1); blau(i,Pg((34,12),(40,6),(56,22),(50,28))); i.stroke(L((30,58),(58,58)),A3,AW)
@model('extend_law')
def _(i): eb(i,'M6 50C18 40 24 40 34 46L34 26C24 20 18 20 6 30Z',P1); i.stroke('M34 46L34 26C42 24 50 18 58 8L58 42C50 46 42 48 34 46Z',INK,OW,fill=A2); [i.stroke(L((x,a),(x,b)),A1,2.2) for x,a,b in((42,28,43),(50,23,40))]
@model('extrude_cut')
def _(i): p=grey_cube(i,50); q=lambda x,y,z:p.p(x,y,z); i.stroke(poly([q(-6,-6,24),q(6,-6,24),q(6,6,24),q(-6,6,24)]),INK,OW,fill=A2); arrow(i,(32,3),(32,24),gap=1.2)
@model('face_offset_curve')
def _(i): eb(i,Pg((4,40),(32,24),(60,40),(32,56)),P1); i.stroke('M14 40Q24 32 32 40T50 40'.replace('T50 40','Q40 48 50 40'),GUIDE,2.55,dash='4 4'); i.stroke('M16 31Q25 23 33 31Q41 39 51 31',A3,AW)
@model('favorite_look')
def _(i): i.stroke(ell(28,30,22),INK,OW,fill=P1); i.stroke(ellarc(28,30,14,14,190,260),GAP,3); s=[(46+15*(1 if k%2==0 else .45)*math.sin(k*math.pi/5),44-15*(1 if k%2==0 else .45)*math.cos(k*math.pi/5)) for k in range(10)]; i.stroke(poly(s),GAP,7); i.stroke(poly(s),INK,2.55,fill=A2)
@model('frame_cope')
def _(i): eb(i,rrect(38,5,56,59,2),P2); eb(i,'M5 22L40 22L40 27L46 27L46 37L40 37L40 42L5 42Z',P1); i.stroke(L((40,22),(40,27),(46,27),(46,37),(40,37),(40,42)),A3,AW)
def knoten(i,z=None):
    p=Iso(1.08,30,46); p.box(i,-16,-9,0,16,9,4); p.box(i,-16,-9,4,-12,9,32); return p
@model('gusset')
def _(i): p=knoten(i); d=p.poly((-12,2,4),(12,2,4),(-12,2,26)); i.stroke(d,INK,OW,fill=A2)
def knotenblech(n,y):
    @model(n)
    def _(i): p=knoten(i); i.stroke(p.poly((-12,y,4),(12,y,4),(-12,y,26)),INK,OW,fill=A2); i.stroke(poly([p.p(-12,0,32),p.p(-12,0,4),p.p(16,0,4)],False),GUIDE,2,dash='3 4')
knotenblech('gusset_side_center',0); knotenblech('gusset_side_negative',-8); knotenblech('gusset_side_positive',8)
@model('helix')
def _(i):
    i.fill('M14 10L14 54A18 6 0 0 0 50 54L50 10A18 6 0 0 0 14 10Z',P1)
    for y in(14,28,42): i.stroke('M50 %dA18 6 0 0 0 14 %d'%(y,y+7),GUIDE,2.2)
    for y in(7,21,35,49): i.stroke('M14 %dA18 6 0 0 0 50 %d'%(y,y+7),A3,AW)
@model('jog')
def _(i): i.stroke(L((5,46),(27,46),(37,20),(59,20)),INK,13); i.stroke(L((5,46),(27,46),(37,20),(59,20)),P1,8); i.stroke(L((27,46),(37,20)),A2,8)
@model('joint_folder')
def _(i): eb(i,'M5 14L24 14L29 20L59 20L59 54L5 54Z',P1); i.stroke(L((22,37),(43,37)),A3,AW); i.stroke(ell(22,37,7),A3,2.55,fill=A1); i.dot(44,37,5,A3)
@model('merge_lines')
def _(i): i.stroke(L((5,20),(34,20)),GUIDE,AW); i.stroke(L((24,30),(59,30)),GUIDE,AW); i.stroke(L((5,50),(59,50)),A3,AW); i.dot(5,50,4,A3); i.dot(59,50,4,A3)
@model('midsurface')
def _(i): p=Iso(1.08,32,38); p.box(i,-4,-14,0,-2.5,14,24); i.stroke(p.poly((3,-14,0),(3,14,0),(3,14,24),(3,-14,24)),INK,OW,fill=A2); i.stroke(p.poly((10,-14,0),(10,14,0),(10,14,24),(10,-14,24)),INK,OW)
@model('overhang_analysis')
def _(i): eb(i,Pg((22,56),(22,34),(6,12),(58,12),(42,34),(42,56)),P1); i.stroke(L((22,34),(6,12)),A3,AW+1); i.stroke(L((58,12),(42,34)),A3,AW+1); i.stroke(L((6,60),(58,60)),GUIDE,2.55)
@model('plane_auto')
def _(i): i.stroke(Pg((5,40),(33,24),(59,40),(31,56)),A3,2.55,fill=A1); s=[(32+12*(1 if k%2==0 else .3)*math.sin(k*math.pi/4),16-12*(1 if k%2==0 else .3)*math.cos(k*math.pi/4)) for k in range(8)]; i.fill(poly(s),A3)
@model('plane_square_to_line')
def _(i): i.stroke(L((6,54),(26,38)),INK,AW); i.stroke(Pg((22,16),(42,28),(42,58),(22,46)),A3,2.55,fill=A1); i.stroke(L((32,34),(58,12)),INK,AW); i.dot(32,35,3.6,A3)
@model('rect_edge_center')
def _(i): i.stroke(rrect(7,14,57,50,1),A3,AW); i.dot(7,32,5.4,INK); i.stroke(L((14,32),(50,32)),GUIDE,2.4,dash='4 5')
@model('rotate_member')
def _(i): p=Iso(1.2,32,44); p.box(i,-6,-6,0,6,6,30); i.stroke(ellarc(32,36,26,13,20,200),A3,AW); i.fill(Pg((3,26),(16,30),(6,40)),A3)
@model('shaft_spline')
def _(i):
    n=8; q=[]
    for k in range(n):
        a=2*math.pi*k/n
        for da,r in((-.24,18),(-.18,26),(.18,26),(.24,18)): q.append((32+r*math.cos(a+da),32+r*math.sin(a+da)))
    i.stroke(poly(q),INK,OW,fill=P1); i.stroke(ell(32,32,9),A3,AW,fill=A1)
@model('sheet_tab')
def _(i): eb(i,Pg((5,38),(31,23),(57,38),(31,53)),P1); i.stroke(Pg((38,27),(47,32),(59,25),(50,20)),INK,OW,fill=A2)
@model('sketch3d')
def _(i): [i.stroke(L((22,42),q),GUIDE,2.55) for q in((22,8),(54,52),(6,56))]; i.stroke('M12 30C22 6 34 30 40 34C48 38 54 28 56 14',A3,AW); i.dot(12,30,4,INK); i.dot(56,14,4,INK)
@model('timeline_1d')
def _(i): i.stroke(L((4,32),(60,32)),GUIDE,2.55); [kl(i,x,25,14,c) for x,c in((6,P1),(25,A2),(44,P1))]
@model('timeline_2d')
def _(i): i.stroke(L((13,16),(51,16)),GUIDE,2.55); i.stroke(L((13,16),(26,46),(51,46)),GUIDE,2.55); [kl(i,x,y,14,c) for x,y,c in((6,9,P1),(25,9,P1),(44,9,P1),(25,39,A2),(44,39,A2))]
def tnetz(i,akt=()):
    def q(u,v): return (6+u*42+v*10, 40-v*28+10*math.sin(u*math.pi)*-1+u*8)
    def zelle(a,b,c,d): return 'M%s %sQ%s %s %s %sL%s %sQ%s %s %s %sZ'%tuple(f(t) for p in (q(a,c),q((a+b)/2,c),q(b,c),q(b,d),q((a+b)/2,d),q(a,d)) for t in p)
    return q,zelle
def tspl(n,zellen):
    @model(n)
    def _(i):
        q,z=tnetz(i)
        for a,b,c,d,col in zellen: i.stroke(z(a,b,c,d),INK,OW,fill=col)
h=.5
tspl('tspline',[(0,h,h,1,P1),(h,1,h,1,P2),(0,h,0,h,P2),(h,1,0,h,A2)])
tspl('tspline_split',[(0,h,0,1,P1),(h,.75,h,1,A1),(.75,1,h,1,A2),(h,.75,0,h,A2),(.75,1,0,h,A1)])
tspl('tspline_split_lengthwise',[(0,1,.67,1,P1),(0,1,.33,.67,A2),(0,1,0,.33,P1)])
tspl('tspline_split_crosswise',[(0,.33,0,1,P1),(.33,.67,0,1,A2),(.67,1,0,1,P1)])
@model('tspline_merge')
def _(i): i.stroke('M4 18Q14 12 25 20L25 48Q14 40 4 46Z',INK,OW,fill=P1); i.stroke('M39 20Q50 12 60 18L60 46Q50 40 39 48Z',INK,OW,fill=P2); i.stroke(L((25,20),(25,48)),A3,AW); i.stroke(L((39,20),(39,48)),A3,AW); i.stroke(L((29,34),(35,34)),A3,2.55)
@model('wedge')
def _(i):
    p=Iso(1.12,32,40); i.fill(p.poly((-14,10,0),(14,10,0),(-14,10,20)),P2); i.fill(p.poly((-14,-10,20),(-14,10,20),(14,10,0),(14,-10,0)),A2)
    for d in(p.poly((-14,10,0),(14,10,0),(-14,10,20)),p.poly((-14,-10,20),(-14,10,20),(14,10,0),(14,-10,0))): i.stroke(d,INK,OW)
# Ansichten: Würfel, die gemeinte Seite blau; verdeckte Seiten sieht man durch einen offenen Würfel
def ansicht(n,face,offen):
    @model('view_'+n)
    def _(i):
        p=cube_projection(54); a,b,z=12,12,24
        S={'top':[(-a,-b,z),(a,-b,z),(a,b,z),(-a,b,z)],'bottom':[(-a,-b,0),(a,-b,0),(a,b,0),(-a,b,0)],
           'front':[(-a,b,z),(a,b,z),(a,b,0),(-a,b,0)],'back':[(-a,-b,z),(a,-b,z),(a,-b,0),(-a,-b,0)],
           'right':[(a,-b,z),(a,b,z),(a,b,0),(a,-b,0)],'left':[(-a,-b,z),(-a,b,z),(-a,b,0),(-a,-b,0)]}
        if not offen:
            for k,c in(('front',P2),('right',P3),('top',P1)): i.fill(p.poly(*S[k]),A2 if k==face else c)
        else:
            i.fill(p.poly(*S[face]),A2)
            if face!='bottom': pass
        for k in('front','right','top'): i.stroke(p.poly(*S[k]),INK,OW)
ansicht('top','top',0); ansicht('front','front',0); ansicht('right','right',0)
ansicht('bottom','bottom',1); ansicht('back','back',1); ansicht('left','left',1)
@model('view_iso')
def _(i): grey_cube(i,50); i.stroke(ell(32,32,5),GAP,3,fill=A3); 
# ---------- Schweißen ----------
OB,UN=22,46 # Blech im Schnitt: Ober- und Unterkante
def nut(n,links,rechts,naht_):
    @model('weld_groove_'+n)
    def _(i): i.stroke(links,INK,OW,fill=P1); i.stroke(rechts,INK,OW,fill=P2); i.stroke(naht_,INK,OW,fill=A2)
def spiegel(q): return [(64-x,y) for x,y in q]
def nahtform(l,r,ob=4,unten=0):
    a,b=l[0],r[0]; d='M%s %sQ32 %s %s %s'%(f(a[0]),f(a[1]),f(a[1]-2*ob),f(b[0]),f(b[1]))
    d+=''.join('L%s %s'%(f(x),f(y)) for x,y in r[1:])
    if unten: d+='Q32 %s %s %s'%(f(r[-1][1]+2*unten),f(l[-1][0]),f(l[-1][1])); rest=l[:-1]
    else: rest=l
    return d+''.join('L%s %s'%(f(x),f(y)) for x,y in reversed(rest))+'Z'
def gerade(n,l,r=None,unten=0):
    r=r or spiegel(l); nut(n,Pg((4,OB),*l,(4,UN)),Pg((60,OB),*r,(60,UN)),nahtform(l,r,4,unten))
steil=[(30,OB),(30,UN)]
gerade('square',[(28,OB),(28,UN)])
gerade('v',[(18,OB),(31,UN)]); gerade('y',[(19,OB),(31,36),(31,UN)]); gerade('x',[(20,OB),(31,34),(20,UN)],unten=4)
gerade('bevel',[(20,OB),(33,UN)],[(35,OB),(35,UN)]); gerade('hy',[(20,OB),(33,37),(33,UN)],[(35,OB),(35,UN)]); gerade('k',[(21,OB),(33,34),(21,UN)],[(35,OB),(35,UN)],unten=4)
bo=lambda x0,x1,y1,k=6:[(x0+(x1-x0)*(1-math.cos(t*math.pi/2/k)),OB+(y1-OB)*math.sin(t*math.pi/2/k)) for t in range(k+1)]
gerade('u',bo(18,31,40)+[(31,UN)]); gerade('j',bo(18,33,40)+[(33,UN)],[(35,OB),(35,UN)])
def blech2(i,y=34,h=16): eb(i,Pg((4,y),(60,y),(60,y+h),(4,y+h)),P2)
def lap(i): eb(i,Pg((4,34),(46,34),(46,46),(4,46)),P1); eb(i,Pg((18,22),(60,22),(60,34),(18,34)),P2)
def tee(i): eb(i,Pg((4,44),(60,44),(60,56),(4,56)),P2); eb(i,Pg((26,6),(38,6),(38,44),(26,44)),P1)
def stumpf(i,g=2): eb(i,Pg((4,OB),(32-g,OB),(32-g,UN),(4,UN)),P1); eb(i,Pg((60,OB),(32+g,OB),(32+g,UN),(60,UN)),P2)
def blitz(i,x,y): i.fill(Pg((x+3,y),(x-7,y+13),(x-1,y+13),(x-4,y+23),(x+7,y+8),(x+1,y+8)),A3)
def raupe(i,y=34,x0=8,x1=56,n=6): # Schweißraupe von oben, Schuppen
    s=(x1-x0)/n; i.stroke(rrect(x0,y-7,x1,y+7,7),INK,OW,fill=A2); [i.stroke(ellarc(x0+s*k,y,5,6.4,-80,80),A1,2.2) for k in range(1,n)]
@model('weld')
def _(i): tee(i); i.stroke('M38 26Q41 41 56 44L38 44Z',INK,OW,fill=A2); i.stroke('M26 26Q23 41 8 44L26 44Z',INK,OW,fill=A2)
@model('weld_check')
def _(i): eb(i,Pg((4,42),(46,42),(46,54),(4,54)),P2); eb(i,Pg((10,6),(21,6),(21,42),(10,42)),P1); i.stroke(Pg((21,24),(21,42),(39,42)),INK,OW,fill=A2); i.stroke(L((50,42),(59,55)),A3,6); i.stroke(ell(43,30,12),GAP,8); i.stroke(ell(43,30,12),A3,AW)
@model('weld_backing_run')
def _(i): l=[(20,18),(31,40)]; r=spiegel(l); eb(i,Pg((4,18),*l,(4,40)),P1); eb(i,Pg((60,18),*r,(60,40)),P2); i.stroke(nahtform(l,r,3),INK,OW,fill=A1); i.stroke('M21 41A11 11 0 0 0 43 41Z',INK,OW,fill=A3)
@model('weld_convert')
def _(i): i.stroke(L((8,14),(30,14)),GUIDE,AW,dash='5 6'); i.stroke(ellarc(30,32,18,18,-60,40),A3,AW); i.fill(Pg((34,50),(48,53),(50,38)),A3); raupe(i,50,5,33,3)
@model('weld_define')
def _(i): eb(i,Pg((4,38),(60,38),(60,54),(4,54)),P2); i.stroke('M12 38A15 13 0 0 1 42 38Z',INK,OW,fill=A2); i.stroke(L((50,8),(50,26)),A3,AW); i.stroke(L((41,17),(59,17)),A3,AW)
def ordner(i): eb(i,'M5 13L24 13L29 19L59 19L59 54L5 54Z',P1)
@model('weld_folder')
def _(i): ordner(i); raupe(i,37,13,51,4)
@model('weld_folder_tack')
def _(i): ordner(i); [i.stroke(ell(x,37,5.4),INK,OW,fill=A2) for x in(18,32,46)]
@model('weld_new_bead')
def _(i): raupe(i,44,5,51,5); i.stroke(L((48,7),(48,27)),A3,AW); i.stroke(L((38,17),(58,17)),A3,AW)
def zustand(n,zeichen):
    @model('weld_state_'+n)
    def _(i): raupe(i,46,5,47,4); zeichen(i)
zustand('clash',lambda i:(i.stroke(L((38,8),(56,26)),A3,AW),i.stroke(L((56,8),(38,26)),A3,AW)))
zustand('lost_reference',lambda i:(i.stroke(ell(47,17,12),GUIDE,2.55,dash='5 4'),i.stroke(L((41,23),(53,11)),A3,AW)))
zustand('no_mass',lambda i:(i.stroke(Pg((38,28),(41,14),(55,14),(58,28)),INK,OW,fill=P1),i.stroke(ellarc(48,12,5,5,180,360),INK,OW),i.stroke(L((34,30),(60,6)),A3,AW)))
zustand('tight',lambda i:i.stroke(L((37,17),(45,26),(59,7)),A3,AW))
@model('weld_symbol')
def _(i): i.stroke(L((8,56),(20,30),(59,30)),INK,OW); i.fill(Pg((4,60),(8,47),(16,52)),INK); i.stroke(Pg((32,30),(32,9),(52,30)),A3,AW,fill=A1)
def art(n,fn):
    i=Icon('weld_type_'+n); fn(i); i.recenter(); i.write('model'); done.append('model/weld_type_'+n)
def a_fillet(i): tee(i); i.stroke(Pg((38,24),(38,44),(58,44)),INK,OW,fill=A2)
art('fillet',a_fillet)
def a_groove(i): l=[(16,18),(30,46)]; r=spiegel(l); eb(i,Pg((4,18),*l,(4,46)),P1); eb(i,Pg((60,18),*r,(60,46)),P2); i.stroke(nahtform(l,r,5,3),INK,OW,fill=A2)
art('groove',a_groove)
def a_gf(i): eb(i,Pg((4,44),(60,44),(60,56),(4,56)),P2); eb(i,Pg((22,6),(38,6),(38,30),(22,44)),P1); i.stroke(Pg((38,24),(56,44),(22,44),(38,30)),INK,OW,fill=A2)
art('groove_fillet',a_gf)
def a_bead(i): i.stroke(L((5,56),(59,56)),INK,OW); raupe(i,38,6,58,6); i.stroke(L((6,20),(46,20)),A3,2.55); i.fill(Pg((57,20),(45,14),(45,26)),A3)
art('bead_line',a_bead)
def a_kalt(i): stumpf(i,0); i.stroke(L((32,14),(32,54)),A3,AW); [i.fill(d,A3) for d in(Pg((26,34),(13,27),(13,41)),Pg((38,34),(51,27),(51,41)))]
art('cold_pressure',a_kalt)
def a_diff(i): eb(i,rrect(8,7,56,31,2),P1); eb(i,rrect(8,33,56,57,2),P2); [i.dot(x,y,3,A3) for x,y in((16,27),(27,36),(37,27),(48,37),(21,42),(43,20))]; i.stroke(L((8,32),(56,32)),A3,2.55)
art('diffusion',a_diff)
def a_edge(i): eb(i,Pg((18,18),(31,18),(31,58),(18,58)),P1); eb(i,Pg((33,18),(46,18),(46,58),(33,58)),P2); i.stroke('M16 18A16 12 0 0 1 48 18Z',INK,OW,fill=A2)
art('edge',a_edge)
def a_expl(i): eb(i,Pg((4,48),(60,48),(60,58),(4,58)),P2); eb(i,Pg((4,44),(26,44),(54,30),(58,37),(30,48),(4,48)),P1); s=[(24+15*(1 if k%2==0 else .5)*math.sin(k*math.pi/8),20-15*(1 if k%2==0 else .5)*math.cos(k*math.pi/8)) for k in range(16)]; i.fill(poly(s),A3)
art('explosion',a_expl)
def a_fbutt(i): eb(i,'M4 48L4 38L14 38Q20 38 20 32L20 18L31 18L31 48Z',P1); eb(i,'M60 48L60 38L50 38Q44 38 44 32L44 18L33 18L33 48Z',P2); i.stroke('M18 18A14 11 0 0 1 46 18Z',INK,OW,fill=A2)
art('flanged_butt',a_fbutt)
def a_fcor(i): eb(i,'M4 56L4 45L18 45Q24 45 24 39L24 18L36 18L36 56Z',P1); eb(i,Pg((38,18),(50,18),(50,56),(38,56)),P2); i.stroke('M22 18A15 11 0 0 1 52 18Z',INK,OW,fill=A2)
art('flanged_corner',a_fcor)
def a_reib(i): eb(i,rrect(4,24,31,48,2),P1); eb(i,rrect(33,24,60,48,2),P2); i.stroke(L((32,20),(32,52)),A3,AW); i.stroke(ellarc(18,16,12,8,180,350),A3,AW); i.fill(Pg((36,10),(33,23),(22,15)),A3)
art('friction',a_reib)
def a_fsw(i): stumpf(i,0); blau(i,Pg((20,6),(44,6),(44,22),(20,22)),A1); i.stroke(Pg((27,22),(37,22),(35,40),(29,40)),INK,OW,fill=A3)
art('friction_stir',a_fsw)
def a_fseam(i): lap(i); i.stroke(rrect(24,22,40,42,6),INK,OW,fill=A2); [i.dot(x,14,2.8,A3) for x in(24,32,40)]
art('fusion_seam',a_fseam)
def a_fspot(i): lap(i); i.stroke('M23 22L41 22Q40 38 32 42Q24 38 23 22Z',INK,OW,fill=A2)
art('fusion_spot',a_fspot)
def a_mag(i): lap(i); [i.stroke(ell(x,12,5),A3,2.55,fill=A1) for x in(25,39)]; [i.stroke(ell(x,56,5),A3,2.55,fill=A1) for x in(25,39)]; i.stroke(L((20,34),(44,34)),A3,AW)
art('magnetic_pulse',a_mag)
def a_auf(i): eb(i,Pg((4,36),(60,36),(60,54),(4,54)),P2); [i.stroke('M%d 36A7 9 0 0 1 %d 36Z'%(x,x+14),INK,OW,fill=A2) for x in(8,25,42)]
art('overlay',a_auf)
def a_plug(i): eb(i,Pg((4,38),(60,38),(60,52),(4,52)),P1); eb(i,Pg((4,20),(20,20),(20,38),(4,38)),P2); eb(i,Pg((44,20),(60,20),(60,38),(44,38)),P2); i.stroke('M20 38L20 20Q32 13 44 20L44 38Z',INK,OW,fill=A2)
art('plug_slot',a_plug)
def a_buck(i): eb(i,Pg((4,40),(60,40),(60,54),(4,54)),P2); eb(i,'M4 12L60 12L60 26L42 26A11 11 0 0 1 22 26L4 26Z',P1); i.stroke(ell(32,38,8,5),INK,OW,fill=A2)
art('projection',a_buck)
def a_roll(i): eb(i,Pg((4,28),(60,28),(60,36),(4,36)),P1); i.stroke(ell(32,15,11),INK,OW,fill=P3); i.stroke(ell(32,49,11),INK,OW,fill=P3); [i.dot(x,32,3,A3) for x in(10,21,32,43,54)]
art('resistance_seam',a_roll)
def a_spalt(i): stumpf(i,6); i.stroke(L((26,12),(26,54)),A3,2.55); i.stroke(L((38,12),(38,54)),A3,2.55); i.fill(Pg((25,34),(14,28),(14,40)),A3); i.fill(Pg((39,34),(50,28),(50,40)),A3)
art('root_gap',a_spalt)
def a_nurnaht(i): stumpf(i,0); i.stroke(L((32,18),(32,50)),GAP,8); i.stroke(L((32,14),(32,54)),A3,AW)
art('seam_only',a_nurnaht)
def a_rip(i): p=Iso(1.12,32,36); p.box(i,-15,-13,0,15,13,3); i.stroke(p.poly((-1.6,-13,3),(1.6,-13,3),(1.6,13,3),(-1.6,13,3)),A3,2.55,fill=A1)
art('sheet_rip',a_rip)
def a_punkt(i): eb(i,Pg((4,28),(60,28),(60,36),(4,36)),P1); i.stroke(L((4,32),(60,32)),INK,2); blau(i,Pg((25,4),(39,4),(37,26),(27,26)),A1); blau(i,Pg((25,60),(39,60),(37,38),(27,38)),A1); i.stroke(ell(32,32,8,4.4),INK,2.2,fill=A3)
art('spot',a_punkt)
def a_stake(i): eb(i,Pg((4,38),(60,38),(60,52),(4,52)),P1); eb(i,Pg((4,24),(60,24),(60,38),(4,38)),P2); i.stroke(Pg((19,24),(45,24),(35,45),(29,45)),INK,OW,fill=A2); i.stroke(L((32,5),(32,14)),A3,AW)
art('stake',a_stake)
def a_bolzen(i): eb(i,Pg((4,44),(60,44),(60,56),(4,56)),P2); eb(i,rrect(25,6,39,40,2),P1); [i.stroke(L((25,y),(39,y-4)),INK,2.2) for y in(16,23)]; i.stroke('M18 44Q20 36 25 35L39 35Q44 36 46 44Z',INK,OW,fill=A2)
art('stud',a_bolzen)
def a_us(i): lap(i); [i.stroke(ellarc(32,22,r,r,215,325),A3,2.55) for r in(8,15)]; i.stroke(L((22,34),(42,34)),A3,AW)
art('ultrasonic',a_us)
if os.environ.get('SYMBOL_LISTE'): open(os.environ['SYMBOL_LISTE'],'w').write('\n'.join(sorted(set(done)))+'\n')
print(len(set(done)),'Symbole')
