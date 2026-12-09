def geometry():
    a = gf.box((.3, .3, .3), at=(-.2, 0, 0), tag='widget')
    b = gf.box((.3, .3, .3), at=(.2, 0, 0), tag='widget')
    return gf.assembly([a, b])
