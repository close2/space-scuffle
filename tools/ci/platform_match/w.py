"""World cells <-> screen for the match camera (58 deg, distance 22, fov 45, view y 28..540)."""
import math
P=math.radians(58); T=math.tan(math.pi/8)
class Cam:
    def __init__(s,tx,tz,d=22.,W=1280,top=28,bot=540): s.t=(tx,tz); s.d=d; s.W=W; s.cy=(top+bot)/2; s.f=(bot-top)/2/T
    def s(s,x,z):
        dx=x-s.t[0]; dz=z-s.t[1]          # z grows toward the viewer
        # eye = target + (0, d sinP, d cosP); view axes: fwd=(0,-sinP,-cosP) up=(0,cosP,-sinP)
        ry=-s.d*math.sin(P); rz=dz-s.d*math.cos(P)
        dep=-ry*math.sin(P)-rz*math.cos(P); up=ry*math.cos(P)-rz*math.sin(P)
        return round(s.W/2+s.f*dx/dep), round(s.cy-s.f*up/dep)
    def w(s,px,py):
        u=(px-s.W/2)/s.f; v=(s.cy-py)/s.f
        dy=v*math.cos(P)-math.sin(P); dz=-v*math.sin(P)-math.cos(P); k=s.d*math.sin(P)/-dy
        return s.t[0]+u*k, s.t[1]+s.d*math.cos(P)+dz*k
if __name__=='__main__':
    c=Cam(16.5,15.5)
    for p in [(0,28),(1279,28),(0,539),(1279,539),(640,284)]: print(p,'%.1f %.1f'%c.w(*p))
    print(c.s(14.5,13.5),c.s(16.5,7.5),c.s(17.5,21.5))
