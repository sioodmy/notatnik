import unittest

from PySide6.QtGui import QGuiApplication

import host

SAMPLE_PDF = b"""%PDF-1.4
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >> endobj
4 0 obj << /Length 28 >> stream
0 0 1 rg 20 50 160 200 re f
endstream endobj
xref
0 5
0000000000 65535 f 
0000000009 00000 n 
0000000058 00000 n 
0000000115 00000 n 
0000000202 00000 n 
trailer << /Size 5 /Root 1 0 R >>
startxref
280
%%EOF"""


class PdfSessionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls._app = QGuiApplication.instance() or QGuiApplication(
            ["test", "-platform", "offscreen"]
        )

    def test_load_render_and_crop(self):
        sess = host.PdfSession()
        info = sess.load_bytes("lista_zadan.pdf", SAMPLE_PDF)
        self.assertTrue(info["ok"])
        self.assertEqual(info["title"], "lista_zadan.pdf")
        self.assertEqual(info["pageCount"], 1)
        self.assertEqual(len(info["pages"]), 1)

        page = sess.render_page(0, 480)
        self.assertTrue(page["ok"])
        self.assertEqual(page["width"], 480)
        self.assertTrue(page["dataURL"].startswith("data:image/jpeg;base64,"))

        crop = sess.crop_region(0, 0.1, 0.2, 0.5, 0.3)
        self.assertTrue(crop["ok"])
        self.assertTrue(crop["dataURL"].startswith("data:image/"))
        self.assertGreater(crop["width"], 80)
        self.assertGreater(crop["height"], 80)
        sess.close()

    def test_rejects_non_pdf(self):
        sess = host.PdfSession()
        with self.assertRaises(ValueError):
            sess.load_bytes("bad.pdf", b"not a pdf")


if __name__ == "__main__":
    unittest.main()
