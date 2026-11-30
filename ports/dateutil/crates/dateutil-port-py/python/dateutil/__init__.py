"""Written by Portwright. The integrity gate accepts this file only unchanged.

The package root of a Rust port: it copies names from the compiled module and runs nothing
else. The port decides what the package shows: its __all__, as maturin's own root does, and
the names in __wrapper_names__, such as __version__, submodules or a module __getattr__.
"""
from . import dateutil as _portwright_native
from .dateutil import *

__doc__ = _portwright_native.__doc__
if hasattr(_portwright_native, "__all__"):
    __all__ = _portwright_native.__all__
# Never the import machinery's own names: a __path__ from elsewhere would load another
# package's Python as this package's submodules.
globals().update({_name: getattr(_portwright_native, _name)
                  for _name in getattr(_portwright_native, "__wrapper_names__", ())
                  if _name not in ("__path__", "__spec__", "__loader__", "__name__", "__package__",
                                   "__file__", "__cached__", "__builtins__")})
del _portwright_native
