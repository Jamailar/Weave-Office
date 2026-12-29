#!/usr/bin/env python3
"""Write the two inputs for tests/native_ui_files.rs into a new directory.

The edited documents must be saved through the application's GUI.
This tool does not write any of the expected GUI outputs or launch the app.
"""

import argparse
from pathlib import Path


# The two RGB rows are green/green/yellow and yellow/green/green. Keep this
# byte-for-byte stable across zlib versions. The native test checks all 78
# bytes in Office media and decodes the replacement pixels from the PDF.
REPLACEMENT = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000030000000208020000001216f14d"
    "0000001549444154789c63d0dd920244bf4ec8310031840300593808d569a9c954"
    "0000000049454e44ae426082"
)


def stream(properties: bytes, data: bytes) -> bytes:
    length = str(len(data)).encode("ascii")
    return b"<< " + properties + b" /Length " + length + b" >>\nstream\n" + data + b"\nendstream"


def source_document() -> bytes:
    """An uncompressed single page using the same PDF syntax as tests/pdf_image_menu.rs."""
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources "
         b"<< /Font << /F1 4 0 R >> /XObject << /Im0 6 0 R >> >> /Contents 5 0 R >>"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        stream(b"", b"BT /F1 16 Tf 36 240 Td (Weave source invoice 123.45) Tj ET\n"
                    b"q 120 0 0 80 36 80 cm /Im0 Do Q\n"),
        stream(b"/Type /XObject /Subtype /Image /Width 3 /Height 2 "
               b"/ColorSpace /DeviceRGB /BitsPerComponent 8",
               bytes.fromhex("ff0000 00ff00 0000ff ffff00 00ffff ff00ff")),
    ]
    result = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, obj in enumerate(objects, 1):
        offsets.append(len(result))
        result.extend(f"{i} 0 obj\n".encode("ascii") + obj + b"\nendobj\n")
    xref = len(result)
    size = len(objects) + 1
    result.extend(f"xref\n0 {size}\n0000000000 65535 f \n".encode("ascii"))
    for offset in offsets:
        result.extend(f"{offset:010d} 00000 n \n".encode("ascii"))
    result.extend(f"trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode("ascii"))
    return bytes(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="New directory for this run")
    args = parser.parse_args()
    try:
        args.directory.mkdir(parents=True, exist_ok=False)
        for name, data in (
            ("weave-content-source.pdf", source_document()),
            ("weave-content-replacement.png", REPLACEMENT),
        ):
            path = args.directory / name
            with path.open("xb") as output:
                output.write(data)
            print(path)
    except OSError as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
