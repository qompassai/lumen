"""Fail-closed stand-ins for ``nvdiffrast.torch`` entry points.

Every callable in this module raises
:class:`NvdiffrastStubbedError`. The lumen TRELLIS.2 runner
verifies the imported module carries the stub marker before any
pipeline work happens.
"""

__lumen_stub__ = True


class NvdiffrastStubbedError(RuntimeError):
    """Raised when a stubbed nvdiffrast raster entry point is called."""


def _raise(name):
    raise NvdiffrastStubbedError(
        "nvdiffrast stub: '%s' was called, but nvdiffrast is deliberately "
        "not installed in the trellis2-native environment. The lumen "
        "runner's convert chain must never rasterize (postprocess.to_glb "
        "is out of scope); reaching this call is a defect." % name
    )


class RasterizeCudaContext:
    """Stand-in for nvdiffrast.torch.RasterizeCudaContext (raises)."""

    def __init__(self, *args, **kwargs):
        _raise("RasterizeCudaContext")


class RasterizeGLContext:
    """Stand-in for nvdiffrast.torch.RasterizeGLContext (raises)."""

    def __init__(self, *args, **kwargs):
        _raise("RasterizeGLContext")


def rasterize(*args, **kwargs):
    _raise("rasterize")


def interpolate(*args, **kwargs):
    _raise("interpolate")


def texture(*args, **kwargs):
    _raise("texture")


def antialias(*args, **kwargs):
    _raise("antialias")
