"""静态归档安装与 CRT 门禁的负向回归测试；无需下载原生库。"""
import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from check_binary import check_windows_archive
from pdfium_native import extract_static


class NativeChecks(unittest.TestCase):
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


if __name__ == '__main__':
    unittest.main()
