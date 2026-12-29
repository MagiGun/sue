"""Builds Sue's Android package (APK) without Gradle.

The Rust library is built for each ABI with cargo-ndk, then the SDK's own
tools put it in a package: javac and d8 turn Sue's activity (the one Java
class, which adds the system's file pickers) into classes.dex, aapt2 links
the manifest and icon, zipalign aligns it and apksigner signs it. Phones
and tablets get the same package.

    python packaging/android/build_apk.py --release
    python packaging/android/build_apk.py --abi x86_64        (an emulator)

It needs the Android SDK (ANDROID_HOME) with build-tools, a platform and
the NDK, a Java development kit (javac and keytool), and `cargo install cargo-ndk` with the Rust
targets (`rustup target add aarch64-linux-android armv7-linux-androideabi
x86_64-linux-android`). With no keystore given it signs with the debug
key in ~/.android, making one if there is none; releases pass their own
with --keystore and the SUE_KEYSTORE_PASSWORD environment variable.
"""

import argparse
import os
import pathlib
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from package_version import android_code

ABIS = {
    "arm64-v8a": "aarch64-linux-android",
    "armeabi-v7a": "armv7-linux-androideabi",
    "x86_64": "x86_64-linux-android",
}
ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
PASSWORD_ENV = "SUE_KEYSTORE_PASSWORD"


def newest(folder: pathlib.Path) -> pathlib.Path:
    """The child of `folder` with the highest version number."""
    def key(path: pathlib.Path):
        return [int(part) if part.isdigit() else 0 for part in re.split(r"[.\-]", path.name)]
    children = [child for child in folder.iterdir() if child.is_dir()]
    if not children:
        sys.exit(f"nothing in {folder}")
    return max(children, key=key)


def tool(folder: pathlib.Path, name: str) -> str:
    for candidate in (name, name + ".exe", name + ".bat"):
        if (folder / candidate).exists():
            return str(folder / candidate)
    sys.exit(f"{name} is not in {folder}")


def run(command, *, env=None, password=None, **kwargs) -> None:
    # Build tools, dependency fetches and verification need no signing secret.
    child = dict(os.environ if env is None else env)
    child.pop(PASSWORD_ENV, None)
    if password is not None:
        child[PASSWORD_ENV] = password
        # Keep signer output out of logs and CalledProcessError, even if
        # a failing tool echoes its inputs. Verification runs separately.
        kwargs.update(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print("+", " ".join(str(part) for part in command), flush=True)
    subprocess.run([str(part) for part in command], check=True, env=child, **kwargs)


def create_debug_key(keytool, keystore) -> None:
    run([
        keytool, "-genkeypair", "-keystore", keystore, "-storepass:env", PASSWORD_ENV,
        "-alias", "androiddebugkey", "-keypass:env", PASSWORD_ENV,
        "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
        "-dname", "CN=Android Debug,O=Android,C=US",
    ], password="android")


def sign_apk(signer, keystore, alias, aligned, final, *, trial: bool) -> None:
    password = "android" if trial else os.environ.get(PASSWORD_ENV, "android")
    run([
        signer, "sign", "--ks", keystore, "--ks-key-alias", alias,
        "--ks-pass", f"env:{PASSWORD_ENV}", "--key-pass", f"env:{PASSWORD_ENV}",
        "--out", final, aligned,
    ], password=password)
    run([signer, "verify", "--verbose", final])


def version() -> str:
    """SUE_VERSION (set by the Release workflow from the version typed or
    the tag pushed), else Cargo.toml's."""
    if os.environ.get("SUE_VERSION"):
        return os.environ["SUE_VERSION"].lstrip("v")
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    found = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    return found.group(1) if found else "0.0.0"


def winit_config(work: pathlib.Path, abis: list[str], env: dict[str, str]) -> str:
    """On a clean runner the adapter needs the crate before cargo ndk runs."""
    from winit_input import MissingArchive, prepare_winit_input
    try:
        return prepare_winit_input(ROOT, work)
    except MissingArchive:
        command = ["cargo", "fetch", "--locked"]
        for abi in abis:
            command += ["--target", ABIS[abi]]
        run(command, cwd=ROOT, env=env)
        return prepare_winit_input(ROOT, work)


def trial_manifest(xml: str) -> str:
    """Install alongside Sue. The system picker grants access to chosen files."""
    android = "http://schemas.android.com/apk/res/android"
    ET.register_namespace("android", android)
    key = "{" + android + "}"
    root = ET.fromstring(xml)
    app = root.find("application")
    if root.get("package") != "com.magigun.sue" or app is None:
        sys.exit("Unexpected base Android application id")
    if not any(a.get(key + "name") == "com.magigun.sue.SueActivity" for a in app.findall("activity")):
        sys.exit("The trial needs the fully qualified SueActivity for JNI")
    root.set("package", "com.magigun.sue.trial")
    app.set(key + "label", "Sue Trial")
    app.set(key + "allowBackup", "false")
    app.attrib.pop(key + "requestLegacyExternalStorage", None)
    # Keep online content, omit all-files access, shared media and the
    # standard app's installer. Trial builds are updated separately.
    for node in list(root):
        if node.tag.startswith("uses-permission") and node.get(key + "name") != "android.permission.INTERNET":
            root.remove(node)
    return ET.tostring(root, encoding="unicode")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--abi", action="append", choices=sorted(ABIS), help="an ABI to build (default: all three)")
    parser.add_argument("--release", action="store_true", help="an optimized build")
    parser.add_argument("--trial", action="store_true",
                        help="install beside Sue with a separate app id, data folder and local debug key")
    parser.add_argument("--sdk", default=os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT"))
    parser.add_argument("--ndk", default=os.environ.get("ANDROID_NDK_HOME"))
    parser.add_argument("--min-sdk", type=int, default=26, help="the oldest Android it runs on (26 is Android 8)")
    parser.add_argument("--target-sdk", type=int, default=35)
    parser.add_argument("--keystore", help="a release keystore (default: the debug key)")
    parser.add_argument("--alias", default="androiddebugkey")
    parser.add_argument("--out", default=str(ROOT / "dist"))
    parser.add_argument("--skip-build", action="store_true", help="package the libraries already built")
    args = parser.parse_args()
    number = version()
    code = android_code(number)

    if not args.sdk:
        default = pathlib.Path.home() / ("AppData/Local/Android/Sdk" if os.name == "nt" else "Android/Sdk")
        args.sdk = str(default)
    sdk = pathlib.Path(args.sdk)
    if not sdk.is_dir():
        sys.exit(f"no Android SDK at {sdk}: set ANDROID_HOME")
    ndk = pathlib.Path(args.ndk) if args.ndk else newest(sdk / "ndk")
    build_tools = newest(sdk / "build-tools")
    platforms = sorted(
        (path for path in (sdk / "platforms").iterdir() if (path / "android.jar").exists()),
        key=lambda path: int(re.sub(r"\D", "", path.name.split(".")[0]) or 0),
    )
    if not platforms:
        sys.exit("no Android platform installed: sdkmanager \"platforms;android-35\"")
    android_jar = platforms[-1] / "android.jar"
    abis = args.abi or list(ABIS)
    profile = "release" if args.release else "debug"
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target").resolve()
    target.mkdir(parents=True, exist_ok=True)
    # Clean only our own packaging subfolder, never another target or symlink.
    work = target / ("android-package-trial" if args.trial else "android-package")
    if work.resolve().parent != target or work.resolve() != work:
        sys.exit(f"unexpected Android packaging path: {work}")
    if work.exists():
        shutil.rmtree(work)
    (work / "res" / "mipmap-xxxhdpi").mkdir(parents=True)
    env = dict(os.environ, ANDROID_NDK_HOME=str(ndk), ANDROID_HOME=str(sdk))

    # The Rust library, one per ABI.
    libs = work / "lib"
    if not args.skip_build:
        command = ["cargo", "ndk", "-P", str(args.min_sdk), "-o", libs]
        for abi in abis:
            command += ["-t", abi]
        command += ["build", "-p", "sue-android", "--locked", "--config", winit_config(work, abis, env)]
        if args.release:
            command.append("--release")
        run(command, cwd=ROOT, env=env)
    else:
        for abi in abis:
            built = target / ABIS[abi] / profile / "libsue_android.so"
            (libs / abi).mkdir(parents=True, exist_ok=True)
            shutil.copy2(built, libs / abi / built.name)
    if args.release:
        strip = next((ndk / "toolchains" / "llvm" / "prebuilt").iterdir()) / "bin"
        for library in libs.rglob("*.so"):
            run([tool(strip, "llvm-strip"), "--strip-unneeded", library])

    # Sue's activity, compiled against the platform and turned into Dalvik
    # bytecode.
    classes = work / "classes"
    classes.mkdir()
    sources = sorted((HERE / "java").rglob("*.java"))
    javac = shutil.which("javac") or str(pathlib.Path(os.environ.get("JAVA_HOME", "")) / "bin" / "javac")
    run([
        javac, "-source", "8", "-target", "8", "-bootclasspath", android_jar, "-Xlint:-options",
        "-encoding", "UTF-8", "-d", classes, *sources,
    ])
    dex = work / "dex"
    dex.mkdir()
    run([
        tool(build_tools, "d8"), "--min-api", args.min_sdk, "--lib", android_jar,
        "--output", dex, *sorted(classes.rglob("*.class")),
    ])

    # The manifest and the icon, linked against the platform.
    manifest = (HERE / "AndroidManifest.xml").read_text(encoding="utf-8")
    manifest = manifest.replace("@VERSION_CODE@", str(code)).replace("@VERSION_NAME@", number)
    if args.trial:
        manifest = trial_manifest(manifest)
    (work / "AndroidManifest.xml").write_text(manifest, encoding="utf-8")
    shutil.copy2(ROOT / "assets" / "icons" / "sue_tile_1024.png", work / "res" / "mipmap-xxxhdpi" / "ic_launcher.png")
    shutil.copytree(HERE / "res", work / "res", dirs_exist_ok=True)
    aapt2 = tool(build_tools, "aapt2")
    run([aapt2, "compile", "--dir", work / "res", "-o", work / "res.zip"])
    base = work / "base.apk"
    run([
        aapt2, "link", "-o", base, "-I", android_jar,
        "--manifest", work / "AndroidManifest.xml",
        "--min-sdk-version", args.min_sdk, "--target-sdk-version", args.target_sdk,
        work / "res.zip",
    ])
    with zipfile.ZipFile(base, "a", compression=zipfile.ZIP_DEFLATED) as package:
        package.write(dex / "classes.dex", "classes.dex")
        for library in sorted(libs.rglob("*.so")):
            package.write(library, f"lib/{library.parent.name}/{library.name}")
        # The license travels with every copy.
        package.write(ROOT / "LICENSE", "assets/LICENSE")
        package.write(ROOT / "NOTICE", "assets/NOTICE")

    aligned = work / "aligned.apk"
    run([tool(build_tools, "zipalign"), "-f", "-p", "4", base, aligned])

    # Signed with the release key, or the debug key.
    keystore = pathlib.Path(args.keystore) if args.keystore else pathlib.Path.home() / ".android" / "debug.keystore"
    if args.trial:
        if args.keystore or args.alias != "androiddebugkey":
            sys.exit("--trial always uses its own development key")
        keystore = target / "android-trial" / "debug.keystore"
    if not keystore.exists():
        if args.keystore:
            sys.exit(f"no keystore at {keystore}")
        keystore.parent.mkdir(parents=True, exist_ok=True)
        keytool = shutil.which("keytool") or str(pathlib.Path(os.environ.get("JAVA_HOME", "")) / "bin" / "keytool")
        create_debug_key(keytool, keystore)
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    suffix = "" if set(abis) == set(ABIS) else "-" + "-".join(abis)
    application = "Sue-Trial" if args.trial else "Sue"
    final = out / f"{application}-{number}-android{suffix}{'' if args.release else '-debug'}.apk"
    sign_apk(tool(build_tools, "apksigner"), keystore, args.alias, aligned, final, trial=args.trial)
    print(final)


if __name__ == "__main__":
    main()
