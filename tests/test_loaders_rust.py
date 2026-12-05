# Test loader behavior with rust engines

import os
import tempfile

from jutsu import Environment
from jutsu.bccache import BytecodeCache
from jutsu.loaders import (
    BaseLoader, FileSystemLoader, PackageLoader, DictLoader,
    FunctionLoader, PrefixLoader, ChoiceLoader, ModuleLoader
)


class _SpyBytecodeCache(BytecodeCache):
    """In-memory bytecode cache that counts stores and hits, so a test can
    prove a real cache hit (no recompile) rather than only that rendering
    succeeds.  Pure-python: works with or without the rust core present."""

    def __init__(self):
        self._store = {}
        self.stores = 0
        self.hits = 0

    def load_bytecode(self, bucket):
        data = self._store.get(bucket.key)
        if data is not None:
            bucket.bytecode_from_string(data)
            if bucket.code is not None:
                self.hits += 1

    def dump_bytecode(self, bucket):
        self._store[bucket.key] = bucket.bytecode_to_string()
        self.stores += 1


def test_filesystem_loader():
    """Test FileSystemLoader functionality."""
    with tempfile.TemporaryDirectory() as tmpdir:
        # Create test template
        template_path = os.path.join(tmpdir, 'test.html')
        with open(template_path, 'w') as f:
            f.write('{{ name }}')
        
        env = Environment(loader=FileSystemLoader(tmpdir))
        template = env.get_template('test.html')
        result = template.render(name='World')
        assert result == 'World'


def test_package_loader(package_loader):
    """PackageLoader loads and renders under rust engines default-on.

    Uses the shared ``package_loader`` fixture (tests/res/templates).  When the
    core is present and the flag is on, a source-retaining loader's template is
    actually served from rust -- not merely rendered -- so this also pins the
    loader -> rust parse+eval link.
    """
    env = Environment(loader=package_loader)
    t = env.get_template('test.html')
    assert t.render().strip() == 'BAR'
    # nested template in a subdirectory of the package's templates/ dir
    assert env.get_template('foo/test.html').render().strip() == 'FOO'
    from jutsu import rust_eval
    # A plain, extension-free Environment is rust-eligible iff the core is
    # present AND the JUTSU_RUST_EVAL flag is on; only then is this text-only
    # template actually served from rust (not merely rendered via codegen).
    if rust_eval.eligible(env):
        assert t._rust_serve is True


def test_dict_loader():
    """Test DictLoader functionality."""
    templates = {
        'test.html': '{{ name }}',
        'other.html': 'Hello {{ name }}'
    }
    env = Environment(loader=DictLoader(templates))
    template = env.get_template('test.html')
    result = template.render(name='World')
    assert result == 'World'
    
    # Test other template
    template2 = env.get_template('other.html')
    result2 = template2.render(name='World')
    assert result2 == 'Hello World'


def test_function_loader():
    """Test FunctionLoader functionality."""
    def load_template(name):
        if name == 'test.html':
            return '{{ name }}'
        return None
    
    env = Environment(loader=FunctionLoader(load_template))
    template = env.get_template('test.html')
    result = template.render(name='World')
    assert result == 'World'


def test_module_loader():
    """ModuleLoader loads precompiled templates under rust engines default-on.

    Templates are compiled to python modules by ``compile_templates`` and read
    back through ModuleLoader; renders must match the source environment.  This
    loader has no source access, so its templates fall back to python codegen at
    render time even with the flag on -- which is exactly the correct behavior
    (the loader still works end-to-end).
    """
    src = {'a.html': 'A {{ name }}', 'b.html': '{{ n|upper }}'}
    reg_env = Environment(loader=DictLoader(src))
    with tempfile.TemporaryDirectory() as archive:
        reg_env.compile_templates(archive, zip=None)
        mod_env = Environment(loader=ModuleLoader(archive))
        assert (mod_env.get_template('a.html').render(name='X')
                == reg_env.get_template('a.html').render(name='X') == 'A X')
        assert mod_env.get_template('b.html').render(n='ok') == 'OK'


def test_prefix_loader():
    """Test PrefixLoader functionality."""
    loaders = {
        'a': DictLoader({'test.html': 'A: {{ name }}'}),
        'b': DictLoader({'test.html': 'B: {{ name }}'})
    }
    env = Environment(loader=PrefixLoader(loaders, delimiter='/'))

    # Test with prefix a/
    template = env.get_template('a/test.html')
    result = template.render(name='World')
    assert result == 'A: World'

    # Test with prefix b/
    template2 = env.get_template('b/test.html')
    result2 = template2.render(name='World')
    assert result2 == 'B: World'


def test_choice_loader():
    """Test ChoiceLoader functionality."""
    loaders = [
        DictLoader({'test.html': 'A: {{ name }}'}),
        DictLoader({'test.html': 'B: {{ name }}'})
    ]
    env = Environment(loader=ChoiceLoader(loaders))
    template = env.get_template('test.html')
    result = template.render(name='World')
    # ChoiceLoader uses the first loader that finds the template
    assert result == 'A: World'


def test_filesystem_bytecode_cache():
    """Test FileSystemBytecodeCache functionality."""
    with tempfile.TemporaryDirectory() as tmpdir:
        # Create a template file
        template_path = os.path.join(tmpdir, 'test.html')
        with open(template_path, 'w') as f:
            f.write('{{ name }}')
        
        # Create bytecode cache
        from jutsu.bccache import FileSystemBytecodeCache
        bcc = FileSystemBytecodeCache(directory=tmpdir)
        
        # Load template with cache
        env = Environment(loader=FileSystemLoader(tmpdir), bytecode_cache=bcc)
        template = env.get_template('test.html')
        result = template.render(name='World')
        assert result == 'World'
        
        # Reload from cache
        env2 = Environment(loader=FileSystemLoader(tmpdir), bytecode_cache=bcc)
        template2 = env2.get_template('test.html')
        result2 = template2.render(name='World')
        assert result2 == 'World'


def test_bytecode_cache_hit_proven():
    """A second environment sharing a bytecode cache HITS it (no recompile),
    proving the round-trip actually works -- not merely that rendering
    succeeds.  Uses an in-memory spy cache that counts stores and hits."""
    cache = _SpyBytecodeCache()
    loader = DictLoader({'t.html': '{{ name }}'})
    env1 = Environment(loader=loader, bytecode_cache=cache)
    assert env1.get_template('t.html').render(name='A') == 'A'
    stores_after_first = cache.stores
    assert stores_after_first == 1  # first load compiled and stored

    # A fresh environment (its own template-object cache) sharing the same
    # bytecode cache must HIT: it loads the cached code without recompiling.
    env2 = Environment(loader=loader, bytecode_cache=cache)
    assert env2.get_template('t.html').render(name='B') == 'B'
    assert cache.stores == stores_after_first  # no new store -> a real hit
    assert cache.hits >= 1                      # cached code was actually loaded


def test_loader_compatibility_with_rust_engines():
    """Test that all loaders work identically with rust engines default-on."""
    # This tests the integration of loaders with the rust engine behavior
    templates = {
        'test.html': '{{ name }}',
        'other.html': 'Hello {{ name }}'
    }
    
    env = Environment(loader=DictLoader(templates))
    template = env.get_template('test.html')
    result = template.render(name='World')
    assert result == 'World'
