"""原生源码与静态归档安装、CRT 门禁的回归测试。"""
import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from check_binary import (
    check_binary_no_v8_xfa_markers,
    check_macos_archs,
    check_macos_dependencies,
    check_macos_minos,
    check_windows_archive,
)
from native import cmake_options, fetch_source, is_native_ready, native_fingerprint
from pdfium_native import (
    check_forbidden_pdfium_symbols,
    check_required_symbols,
    check_windows_msvc_version,
    extract_static,
)
from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, PLATFORMS, WINDOWS_X64, host_platform, resolve_platform
from sync_licenses import ASSETS_LICENSES, PDFIUM_LICENSE_METADATA, check_licenses, check_native_parity


class NativeChecks(unittest.TestCase):
    def test_fetch_source_replaces_incomplete_cache(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / 'zlib.tar.gz'
            cmake = b'project(zlib)\n'
            with tarfile.open(archive, 'w:gz') as tar:
                member = tarfile.TarInfo('zlib-release/CMakeLists.txt')
                member.size = len(cmake)
                tar.addfile(member, io.BytesIO(cmake))

            dep = {'version': '1.3.1', 'url': archive.as_uri(),
                   'sha256': hashlib.sha256(archive.read_bytes()).hexdigest()}
            cached = root / 'target/sources/zlib-1.3.1'
            cached.mkdir(parents=True)
            (cached / 'partial.txt').touch()

            with patch('native.ROOT', root):
                self.assertEqual(fetch_source('zlib', dep, root), cached)
                self.assertEqual((cached / 'CMakeLists.txt').read_bytes(), cmake)
                self.assertFalse((cached / 'partial.txt').exists())
                self.assertEqual(fetch_source('zlib', dep, root), cached)
            self.assertEqual(list(cached.parent.iterdir()), [cached])

    def test_rejects_dynamic_and_debug_crt(self):
        for directive in ['RuntimeLibrary=MD_DynamicRelease', 'RuntimeLibrary=MDd_DynamicDebug',
                          '/DEFAULTLIB:"MSVCRT"', '/DEFAULTLIB:MSVCRTD',
                          '/DEFAULTLIB:LIBCMTD', '/DEFAULTLIB:MSVCPRT']:
            with self.subTest(directive=directive), patch('check_binary.read', return_value=directive):
                with self.assertRaises(RuntimeError):
                    check_windows_archive(Path('pdfium.lib'))
        with patch('check_binary.read', return_value='/DEFAULTLIB:libcmt.lib\nRuntimeLibrary=MT_StaticRelease'):
            check_windows_archive(Path('pdfium.lib'))

    def test_rejects_unsafe_or_dynamic_archive_members(self):
        for name, kind in [('../escape', tarfile.REGTYPE), ('/absolute', tarfile.REGTYPE),
                           ('link', tarfile.SYMTYPE), ('hardlink', tarfile.LNKTYPE),
                           ('device', tarfile.CHRTYPE), ('lib/libpdfium.so.1', tarfile.REGTYPE),
                           ('bin/pdfium.dll', tarfile.REGTYPE)]:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                archive = root / 'input.tgz'
                with tarfile.open(archive, 'w:gz') as tar:
                    member = tarfile.TarInfo(name)
                    member.type = kind
                    member.linkname = '../escape'
                    tar.addfile(member, io.BytesIO())
                with self.assertRaises(RuntimeError):
                    extract_static(archive, root / 'unpack')

    def test_validates_windows_msvc_version(self):
        self.assertEqual(
            check_windows_msvc_version('14.44', env={'VCToolsVersion': '14.44.35207'}),
            (14, 44),
        )
        self.assertEqual(
            check_windows_msvc_version(
                '14.44',
                env={
                    'VCToolsVersion': '14.37.32822',
                    'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS': r'-C link-arg=/LIBPATH:D:\tools\MSVC\14.44.35207\lib\x64',
                },
            ),
            (14, 44),
        )
        self.assertEqual(
            check_windows_msvc_version('14.44', env={}, cl_output='Microsoft (R) C/C++ Optimizing Compiler Version 19.44.35211 for x64'),
            (14, 44),
        )
        with self.assertRaises(RuntimeError):
            check_windows_msvc_version('14.44', env={'VCToolsVersion': '14.37.32822'}, cl_output='')
        with self.assertRaises(RuntimeError):
            check_windows_msvc_version('14.44', env={}, cl_output='')

    def test_validates_required_pdfium_symbols(self):
        nm_ok = 'FPDF_InitLibrary T 0 0\nFPDFText_CountChars T 0 0\nFPDF_LoadXFA T 0 0\n'
        defined = check_required_symbols(
            Path('pdfium.lib'), ('FPDF_InitLibrary', 'FPDFText_CountChars'), nm_output=nm_ok
        )
        check_forbidden_pdfium_symbols(Path('pdfium.lib'), defined=defined)
        with self.assertRaises(RuntimeError):
            check_required_symbols(Path('pdfium.lib'), ('FPDF_InitLibrary', 'FPDFPage_TransformAnnots'), nm_output=nm_ok)
        for bad_symbol in [
            '_ZN2v87Isolate3NewEv T 0 0\n',
            '?Initialize@V8@v8@@SA_NXZ T 0 0\n',
            'CXFA_Document_Create T 0 0\n',
            'FXJSE_Runtime_Create T 0 0\n',
            'CFXJS_Engine_Init T 0 0\n',
        ]:
            with self.subTest(bad_symbol=bad_symbol):
                with self.assertRaises(RuntimeError):
                    check_forbidden_pdfium_symbols(Path('pdfium.lib'), nm_output=bad_symbol)

    def test_rejects_v8_and_xfa_markers_in_final_binary(self):
        with tempfile.TemporaryDirectory() as temporary:
            clean = Path(temporary) / 'clean.bin'
            clean.write_bytes(b'mdspdf release binary')
            check_binary_no_v8_xfa_markers(clean)
            for marker in [b'v8::internal::Isolate', b'V8_FATAL', b'CXFA_Document', b'FXJSE_Runtime']:
                with self.subTest(marker=marker):
                    dirty = Path(temporary) / 'dirty.bin'
                    dirty.write_bytes(b'prefix' + marker + b'suffix')
                    with self.assertRaises(RuntimeError):
                        check_binary_no_v8_xfa_markers(dirty)

    def test_validates_release_license_bundle_and_detects_drift(self):
        check_licenses(native_dir=Path('nonexistent-native-dir'), require_native=False)
        with tempfile.TemporaryDirectory() as temporary:
            fake = Path(temporary) / 'pdfium'
            (fake / 'licenses').mkdir(parents=True)
            (fake / 'LICENSE').write_text('drifted license', encoding='utf-8')
            with self.assertRaises(RuntimeError):
                check_native_parity(Path(temporary))

    def test_resolves_supported_platforms_and_rejects_unknown(self):
        self.assertEqual(host_platform('win32', 'AMD64'), WINDOWS_X64)
        self.assertEqual(host_platform('linux', 'x86_64'), LINUX_X64)
        self.assertEqual(host_platform('linux', 'aarch64'), LINUX_ARM64)
        self.assertEqual(host_platform('darwin', 'arm64'), MACOS_ARM64)
        self.assertEqual(set(PLATFORMS.keys()), {
            'x86_64-pc-windows-msvc',
            'x86_64-unknown-linux-gnu',
            'aarch64-unknown-linux-gnu',
            'aarch64-apple-darwin',
        })
        self.assertEqual(resolve_platform('aarch64-apple-darwin'), MACOS_ARM64)
        self.assertEqual(resolve_platform('aarch64-unknown-linux-gnu'), LINUX_ARM64)
        self.assertEqual(WINDOWS_X64.archive('pdfium'), 'pdfium.lib')
        self.assertEqual(MACOS_ARM64.archive('pdfium'), 'libpdfium.a')
        for system, machine in [('darwin', 'x86_64'), ('linux', 'riscv64'), ('win32', 'ARM64')]:
            with self.assertRaises(RuntimeError):
                host_platform(system, machine)
        with self.assertRaises(RuntimeError):
            resolve_platform('x86_64-apple-darwin')

    def test_validates_macos_macho_checks_and_symbol_prefix(self):
        self.assertEqual(check_macos_archs('arm64\n'), ['arm64'])
        for bad in ['x86_64\n', 'x86_64 arm64\n', '']:
            with self.assertRaises(RuntimeError):
                check_macos_archs(bad)

        ok_deps = (
            'mdspdf:\n'
            '\t/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation (compatibility version 150.0.0)\n'
            '\t/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics (compatibility version 64.0.0)\n'
            '\t/usr/lib/libc++.1.dylib (compatibility version 1.0.0)\n'
            '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n'
        )
        self.assertEqual(len(check_macos_dependencies(ok_deps)), 4)
        for bad_dep in [
            '\t/opt/homebrew/opt/jpeg/lib/libjpeg.8.dylib (compatibility version 1.0.0)\n',
            '\t/usr/local/lib/libqpdf.dylib (compatibility version 1.0.0)\n',
            '\t@rpath/libpdfium.dylib (compatibility version 1.0.0)\n',
            '\t/usr/lib/libz.1.dylib (compatibility version 1.0.0)\n',
        ]:
            with self.assertRaises(RuntimeError):
                check_macos_dependencies('mdspdf:\n' + bad_dep)

        ok_load = (
            'cmd LC_SOURCE_VERSION\n    version 99.0\n'
            'cmd LC_BUILD_VERSION\n    platform 1\n    minos 12.0\n    sdk 15.0\n'
        )
        self.assertEqual(check_macos_minos(ok_load, '12.0'), '12.0')
        bad_load = 'cmd LC_BUILD_VERSION\n    platform 1\n    minos 13.0\n    sdk 15.0\n'
        with self.assertRaises(RuntimeError):
            check_macos_minos(bad_load, '12.0')
        with self.assertRaises(RuntimeError):
            check_macos_minos('cmd LC_SEGMENT_64\n', '12.0')

        mac_nm = '_FPDF_InitLibrary T 0 0\n_FPDFText_CountChars T 0 0\n'
        check_required_symbols(
            Path('libpdfium.a'),
            ('FPDF_InitLibrary', 'FPDFText_CountChars'),
            nm_output=mac_nm,
            strip_leading_underscore=True,
        )

    def test_accepts_macos_comment_prefixed_pdfium_license(self):
        with tempfile.TemporaryDirectory() as temporary:
            fake = Path(temporary) / 'pdfium'
            (fake / 'licenses').mkdir(parents=True)
            (fake / 'LICENSE').write_bytes((ASSETS_LICENSES / 'pdfium/LICENSE').read_bytes())
            for filename, _, _ in PDFIUM_LICENSE_METADATA:
                src = ASSETS_LICENSES / 'pdfium/licenses' / filename
                dst = fake / 'licenses' / filename
                if filename == 'pdfium.txt':
                    lines = src.read_text(encoding='utf-8').splitlines()
                    prefixed = '\n'.join(
                        (f'// {line}' if line else '//') if i < 27 else line
                        for i, line in enumerate(lines)
                    ) + '\n'
                    dst.write_text(prefixed, encoding='utf-8')
                else:
                    dst.write_bytes(src.read_bytes())
            check_native_parity(Path(temporary))

    def test_native_ready_checks_fingerprint_and_artifacts(self):
        with tempfile.TemporaryDirectory() as temporary:
            prefix = Path(temporary) / 'native'
            (prefix / 'pdfium/lib').mkdir(parents=True)
            (prefix / 'pdfium/licenses').mkdir(parents=True)
            (prefix / 'lib').mkdir(parents=True)
            (prefix / 'licenses').mkdir(parents=True)
            (prefix / 'pdfium/args.gn').write_text('target_os="win"\n', encoding='utf-8')
            (prefix / 'pdfium/lib/pdfium.lib').write_bytes(b'lib')
            for name in ('qpdf.lib', 'zlibstatic.lib', 'jpeg-static.lib'):
                (prefix / 'lib' / name).write_bytes(b'lib')
            fp = native_fingerprint(WINDOWS_X64, with_qpdf_cli=False)
            self.assertFalse(is_native_ready(prefix, WINDOWS_X64, False, fp))
            (prefix / '.mdspdf-native.sha256').write_text(fp + '\n', encoding='utf-8')
            self.assertTrue(is_native_ready(prefix, WINDOWS_X64, False, fp))
            self.assertFalse(is_native_ready(prefix, WINDOWS_X64, False, 'stale-hash'))

    def test_cmake_options_enable_section_gc_flags(self):
        jpeg_dep = {'symbol_renames': {'jpeg_natural_order': 'mdspdf_qpdf_jpeg_natural_order'}}
        qpdf_dep = {'options': ['BUILD_SHARED_LIBS=OFF']}
        win_qpdf = ' '.join(cmake_options('qpdf', qpdf_dep, Path('/prefix'), WINDOWS_X64))
        self.assertIn('/Gy /Gw', win_qpdf)
        linux_qpdf = ' '.join(cmake_options('qpdf', qpdf_dep, Path('/prefix'), LINUX_X64))
        self.assertIn('-ffunction-sections -fdata-sections', linux_qpdf)
        linux_jpeg = ' '.join(cmake_options('jpeg', jpeg_dep, Path('/prefix'), LINUX_X64))
        self.assertIn('-ffunction-sections -fdata-sections', linux_jpeg)
        self.assertIn('-Djpeg_natural_order=mdspdf_qpdf_jpeg_natural_order', linux_jpeg)
        mac_qpdf = ' '.join(cmake_options('qpdf', qpdf_dep, Path('/prefix'), MACOS_ARM64, macos_minos='12.0'))
        self.assertIn('-ffunction-sections -fdata-sections', mac_qpdf)


if __name__ == '__main__':
    unittest.main()
