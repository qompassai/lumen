def geometry():
    body = gf.solid([gf.circle(.3)], .2)
    tool = gf.solid([gf.circle(.1)], .3)
    return gf.cut(body, [tool])
