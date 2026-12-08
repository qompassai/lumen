"""The G-DET-2 fixture: a programme whose geometry draws from the
programme namespace's own `random` root. The reset contract seeds
np.random / random from the run's literal seed (seed_for of the seed
key), so this programme's output must be identical under one seed key
and different under another — the seed-governance claim EXECUTOR.md
section 4 left open (the shipped gear draws nothing)."""


def geometry():
    posts = []
    for i in range(5):
        x = random.uniform(-.9, .9)
        y = random.uniform(-.9, .9)
        h = random.uniform(.3, 1.1)
        posts.append(gf.cylinder(.09, h=h, at=(x, y, h / 2)))
    base = gf.box((2.4, 2.4, .12), at=(0, 0, -.06))
    return gf.assembly([base] + posts)
