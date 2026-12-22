"""Small, offline tests for paint_actions.py."""

import contextlib
import io
from pathlib import Path
import tempfile
import unittest

if __package__:
    from .paint_actions import compile_script, main
else:
    from paint_actions import compile_script, main


HEADER = b"set Proof\naction Test\n"


class ScriptTests(unittest.TestCase):
    def test_native_set_and_field_order(self):
        script = """\
set Sketchbook
# Two actions
action Paper & Ink
  duplicate
  brightness contrast=-0.2 amount=0.1
  grayscale
  gaussian radius=0.5
  binarize threshold=1

action Paper Ink
  hue saturation=1 luminosity=-1 degrees=-180
  posterize levels=32
  mosaic size=200
  invert
  sharpen
  sharpen_strong
  blur
  blur_strong
"""
        expected = b"""\
sue-auto-actions 1
set Sketchbook
[Paper & Ink]
id paper-ink
step layer.duplicate
step filter.brightness
settings filter:brightness:0.1,-0.2
step filter.grayscale
step filter.gaussian
settings filter:gaussian=0.5
step filter.binarize
settings filter:binarize:1
[Paper Ink]
id paper-ink-2
step filter.hue
settings filter:hue:-180,1,-1
step filter.posterize
settings filter:posterize:32
step filter.mosaic
settings filter:mosaic=200
step filter.invert
step filter.sharpen
step filter.sharpen_strong
step filter.blur
step filter.blur_strong
"""
        self.assertEqual(compile_script(script.replace("\n", "\r\n").encode("utf-8-sig")), expected)

    def test_unicode_names_and_id_fallback(self):
        script = "set 紙\naction 線画\nsharpen\naction 墨\nblur"
        output = compile_script(script.encode()).decode()
        self.assertIn("set 紙\n[線画]\nid action\n", output)
        self.assertIn("[墨]\nid action-2\n", output)

    def test_reject_invalid_structure_and_names(self):
        for data in (
            b"", b"# alone", b"set A", b"set A\nblur", b"action A\nblur",
            b"set\naction A\nblur", b"set A\naction\nblur", HEADER,
            HEADER + b"action Other\nblur", HEADER + b"blur\naction End",
            HEADER + b"blur\naction Test\ninvert", HEADER + b"blur\nset B",
            HEADER + b"blur\naction [Next]\nblur", HEADER + b"blur\n\xff",
            b"set A\naction A\rstep file.save\nblur", HEADER + b"blur\0",
            "set A\naction B\u2028step file.save\nblur".encode(),
            b"set " + b"x" * 97 + b"\naction A\nblur",
        ):
            with self.subTest(data=data), self.assertRaises(ValueError):
                compile_script(data)

    def test_reject_non_preview_steps_and_bad_arguments(self):
        for step in (
            "file.save", "auto.run.test", "step layer.new", "dialog", "import os",
            "settings filter:gaussian=5", "invert extra", "duplicate twice",
            "brightness amount=0", "brightness amount=0 amount=1 contrast=0",
            "brightness amount=1.000000000000000001 contrast=0",
            "hue degrees=181 saturation=0 luminosity=0", "mosaic size=3.0",
            "mosaic size=201", "posterize levels=1", "posterize levels=2.5",
            "binarize threshold=-0.1", "gaussian size=1", "gaussian radius=0.49",
            "gaussian radius=nan", "gaussian radius=inf", "gaussian radius=1e999",
            "gaussian radius=2+3", "gaussian radius=1_0", "gaussian radius=" + "1" * 25,
        ):
            with self.subTest(step=step), self.assertRaisesRegex(ValueError, "line 3"):
                compile_script(HEADER + step.encode())
        for first in (b"blur", b"duplicate"):
            with self.assertRaisesRegex(ValueError, "line 4"):
                compile_script(HEADER + first + b"\nduplicate")

    def test_size_limits(self):
        actions = b"set A\n" + b"".join(f"action {n}\nblur\n".encode() for n in range(64))
        steps = HEADER + b"blur\n" * 128
        full = (HEADER + b"blur\n#").ljust(65536, b"x")
        for valid, extra in ((actions, b"action B\nblur"), (steps, b"blur"), (full, b"x")):
            self.assertTrue(compile_script(valid))
            with self.assertRaises(ValueError):
                compile_script(valid + extra)

    def test_documented_scripts(self):
        docs = Path(__file__).resolve().parents[1] / "docs" / "paint-action-scripts.md"
        scripts = docs.read_text(encoding="utf-8").split("```text\n")[1:]
        counts = [compile_script(s.split("```")[0].encode()).count(b"\nid ") for s in scripts]
        self.assertEqual(counts, [3, 1])

    def test_command_line_new_file_only(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "script.txt"
            output = Path(folder) / "test.sueactions"
            args = [str(source), str(output)]
            errors = io.StringIO()
            with contextlib.redirect_stderr(errors):
                source.write_bytes(HEADER + b"blur\nfile.save")
                with self.assertRaises(SystemExit):
                    main(args)
                self.assertIn("line 4", errors.getvalue())
                self.assertFalse(output.exists())
                source.write_bytes(HEADER + b"blur")
                with self.assertRaises(SystemExit):
                    main([str(source), str(output.with_suffix(".txt"))])
                main(args)
                original = output.read_bytes()
                self.assertEqual(original, compile_script(source.read_bytes()))
                source.write_bytes(HEADER + b"invert")
                with self.assertRaises(SystemExit):
                    main(args)
                self.assertIn("already exists", errors.getvalue())
                self.assertEqual(output.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
