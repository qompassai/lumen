def leg(x):
    return gf.cylinder(.05, .5, at=(x, 0, .25))


def geometry():
    top = gf.box((1.0, .6, .08), at=(0, 0, .54), tag='tabletop')
    parts = [top]
    for x in (-.4, .4):
        parts.append(leg(x))
    parts.append(gf.box((.9, .5, .04), at=(0, 0, .2)))
    return gf.assembly(parts)
