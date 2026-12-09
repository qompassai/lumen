def geometry():
    left = gf.box((.3, .3, .3), at=(-.25, 0, 0))
    right = gf.box((.3, .3, .3), at=(.25, 0, 0))
    return gf.assembly([left, right])
