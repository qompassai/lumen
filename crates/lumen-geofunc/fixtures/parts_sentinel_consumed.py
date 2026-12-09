def geometry():
    a = gf.solid([gf.circle(.25)], .2)
    b = gf.solid([gf.circle(.15)], .2, at=(.1, 0, 0))
    return gf.union([a, b])
