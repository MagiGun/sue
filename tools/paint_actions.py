"""Compile a text script into a new Sue Paint Auto Action set, offline."""

import argparse
from decimal import Decimal
from pathlib import Path
import re


MAX_BYTES = 64 * 1024
MAX_ACTIONS = 64
MAX_STEPS = 128  # Preview and Edit Action's limit, including duplicate.
MAX_NAME = 96

# Mirror panels/auto_action/preview/plan.rs. Order matters in the exported
# settings, even when an author supplies the fields in a different order.
FILTERS = {
    "brightness": ("brightness:", {"amount": (-1, 1), "contrast": (-1, 1)}),
    "hue": ("hue:", {"degrees": (-180, 180), "saturation": (-1, 1), "luminosity": (-1, 1)}),
    "gaussian": ("gaussian=", {"radius": (Decimal("0.5"), 100)}),
    "posterize": ("posterize:", {"levels": (2, 32)}),
    "binarize": ("binarize:", {"threshold": (0, 1)}),
    "mosaic": ("mosaic=", {"size": (2, 200)}),
    "invert": ("", {}),
    "grayscale": ("", {}),
    "sharpen": ("", {}),
    "sharpen_strong": ("", {}),
    "blur": ("", {}),
    "blur_strong": ("", {}),
}


def step(command, args, index, line):
    if command == "duplicate":
        if args or index:
            raise ValueError(f"line {line}: duplicate takes no arguments and must come first")
        return ["step layer.duplicate"]
    if command not in FILTERS:
        raise ValueError(f"line {line}: unknown command {command[:48]!r}")
    prefix, fields = FILTERS[command]
    if args and not fields:
        raise ValueError(f"line {line}: {command} takes no arguments")
    values = {}
    for arg in args:
        key, sep, raw = arg.partition("=")
        if not sep or key not in fields or key in values:
            expected = ", ".join(fields)
            raise ValueError(f"line {line}: {command} expects {expected}, each once as name=value")
        whole = key in ("levels", "size")
        pattern = r"[0-9]+" if whole else r"[+-]?[0-9]+(?:\.[0-9]+)?"
        low, high = fields[key]
        if (len(raw) > 24 or not re.fullmatch(pattern, raw)
                or not low <= Decimal(raw) <= high):
            kind = "an integer" if whole else "a number"
            raise ValueError(f"line {line}: {key} must be {kind} from {low} to {high}")
        values[key] = format(Decimal(raw), "f")
    missing = [name for name in fields if name not in values]
    if missing:
        raise ValueError(f"line {line}: {command} needs {', '.join(missing)}")
    result = [f"step filter.{command}"]
    if fields:
        numbers = ",".join(values[name] for name in fields)
        result.append(f"settings filter:{prefix}{numbers}")
    return result


def unique_id(name, used):
    # Match AutoActions::unique and slug, including non-Latin names.
    base = re.sub("[^a-zA-Z0-9]+", "-", name).strip("-").lower() or "action"
    candidate = base
    suffix = 2
    while candidate in used:
        candidate = f"{base}-{suffix}"
        suffix += 1
    used.add(candidate)
    return candidate


def compile_script(data):
    """Validate the whole UTF-8 input before producing any output bytes."""
    if len(data) > MAX_BYTES:
        raise ValueError(f"script exceeds {MAX_BYTES} bytes")
    try:
        script = data.decode("utf-8-sig").replace("\r\n", "\n")
    except UnicodeDecodeError as error:
        raise ValueError("save the script as UTF-8 text") from error

    output = []
    names, ids = set(), set()
    action_line = None
    steps = 0
    for line, text in enumerate(script.split("\n"), 1):
        if not text.expandtabs().isprintable():
            raise ValueError(f"line {line}: unexpected control or invisible character")
        text = text.strip()
        if not text or text.startswith("#"):
            continue
        command, *rest = text.split(maxsplit=1)
        tail = rest[0] if rest else ""
        if not output and command != "set":
            raise ValueError(f"line {line}: start with set followed by its name")
        if command in ("set", "action"):
            if not tail or len(tail) > MAX_NAME or any(c in tail for c in "[]\t"):
                raise ValueError(f"line {line}: use 1 to {MAX_NAME} characters without brackets or tabs")
            if command == "set":
                if output:
                    raise ValueError(f"line {line}: only one set per script")
                output.extend(["sue-auto-actions 1", f"set {tail}"])
                continue
            if action_line and not steps:
                raise ValueError(f"line {action_line}: action has no steps")
            if tail in names:
                raise ValueError(f"line {line}: action name already used")
            if len(names) >= MAX_ACTIONS:
                raise ValueError(f"line {line}: maximum {MAX_ACTIONS} actions per set")
            names.add(tail)
            output.extend([f"[{tail}]", f"id {unique_id(tail, ids)}"])
            action_line, steps = line, 0
        else:
            if not action_line:
                raise ValueError(f"line {line}: start an action before adding steps")
            if steps >= MAX_STEPS:
                raise ValueError(f"line {line}: maximum {MAX_STEPS} steps per action")
            output.extend(step(command, tail.split(), steps, line))
            steps += 1
    if not action_line:
        raise ValueError("expected a named set with at least one action")
    if not steps:
        raise ValueError(f"line {action_line}: action has no steps")
    return ("\n".join(output) + "\n").encode("utf-8")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("script", type=Path, help="UTF-8 script (see docs/paint-action-scripts.md)")
    parser.add_argument("output", type=Path, help="new .sueactions file")
    args = parser.parse_args(argv)
    if args.output.suffix.lower() != ".sueactions":
        parser.error("output must end in .sueactions")
    try:
        with args.script.open("rb") as source:
            result = compile_script(source.read(MAX_BYTES + 1))
        with args.output.open("xb") as destination:
            destination.write(result)
    except FileExistsError:
        parser.error(f"{args.output} already exists. Choose a new file name.")
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
