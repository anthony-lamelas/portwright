"""Written by Portwright. The integrity gate accepts this file only unchanged.

The package root of a Rust port: it copies names from the compiled module and runs nothing
else of its own. The port decides what the package shows: its __all__, as maturin's own root
does, the names in __wrapper_names__ (such as __version__ or a module __getattr__), and the
submodules in __wrapper_lazy__, which its __wrapper_load__(name, stacklevel) builds when they
are first imported, with the stacklevel of the code that imported them, for its warnings.
"""
from . import pygments as _portwright_native
from .pygments import *

__doc__ = _portwright_native.__doc__
if hasattr(_portwright_native, "__all__"):
    __all__ = _portwright_native.__all__
# Never the import machinery's own names: a __path__ from elsewhere would load another
# package's Python as this package's submodules.
globals().update({_name: getattr(_portwright_native, _name)
                  for _name in getattr(_portwright_native, "__wrapper_names__", ())
                  if _name not in ("__path__", "__spec__", "__loader__", "__name__", "__package__",
                                   "__file__", "__cached__", "__builtins__")})


def _portwright_install(scope, native):
    import importlib
    import importlib.machinery
    import sys
    import types

    package = scope["__name__"]
    lazy = tuple(str(name) for name in getattr(native, "__wrapper_lazy__", ()))
    # The compiled module registers its submodules once, when it is first loaded. A package
    # imported again after its modules were dropped from sys.modules gets them back here.
    for name, value in vars(native).items():
        if isinstance(value, types.ModuleType) and name not in lazy:
            sys.modules.setdefault(package + "." + name, value)
    if not lazy:
        return
    load = native.__wrapper_load__
    here = scope["__file__"]

    def stacklevel():
        # How far up the code that asked for the import is, counted as the warnings
        # machinery counts from the loader: importlib's _bootstrap frames don't count,
        # and this file and importlib.import_module are plumbing, not the importer.
        level, frame = 1, sys._getframe(2)
        while frame is not None:
            filename = frame.f_code.co_filename
            if "importlib" in filename and "_bootstrap" in filename:
                frame = frame.f_back
                continue
            level += 1
            if filename != here and filename != importlib.__file__:
                return level
            frame = frame.f_back
        return level

    class Loader:
        def create_module(self, spec):
            return load(spec.name.rpartition(".")[2], stacklevel())

        def exec_module(self, module):
            pass

    class Finder:
        portwright_package = package

        def find_spec(self, fullname, path=None, target=None):
            if fullname.rpartition(".")[0] == package and fullname.rpartition(".")[2] in lazy:
                return importlib.machinery.ModuleSpec(fullname, Loader())
            return None

    sys.meta_path[:] = [finder for finder in sys.meta_path if getattr(finder, "portwright_package", None) != package]
    sys.meta_path.insert(0, Finder())
    fallback = scope.get("__getattr__")

    def __getattr__(name):
        if name in lazy:
            return importlib.import_module("." + name, package)
        if fallback is not None:
            return fallback(name)
        raise AttributeError(f"module {package!r} has no attribute {name!r}")

    scope["__getattr__"] = __getattr__


_portwright_install(globals(), _portwright_native)
del _portwright_install, _portwright_native
