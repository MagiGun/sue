"""Dry runs only. No keystores, Android SDK, process environment or subprocesses."""

import contextlib
import io
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_apk


class Signing(unittest.TestCase):
    def setUp(self):
        self.secret = "fake % password with spaces & punctuation!"
        self.name = "SUE_KEYSTORE_PASSWORD"
        self.parent = {"PATH": "fake-path", self.name: self.secret}
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        fake_os = stack.enter_context(patch.object(build_apk, "os"))
        fake_os.environ = self.parent
        self.run = stack.enter_context(patch.object(build_apk.subprocess, "run"))
        self.output = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))

    def tearDown(self):
        self.assertNotIn(self.secret, self.output.getvalue())
        self.assertEqual(self.parent, {"PATH": "fake-path", self.name: self.secret})
        for call in self.run.call_args_list:
            self.assertNotIn(self.secret, str(call.args))
            self.assertNotIn("android", call.args[0])

    def sign(self, trial=False):
        build_apk.sign_apk("apksigner", "fake.ks", "test-key", "input.apk", "output.apk", trial=trial)

    def test_only_signing_child_receives_password(self):
        build_apk.run(["cargo"], env=self.parent)
        self.sign()
        build, sign, verify = self.run.call_args_list
        self.assertEqual(build.kwargs["env"], {"PATH": "fake-path"})
        self.assertEqual(verify.kwargs["env"], {"PATH": "fake-path"})
        self.assertEqual(sign.kwargs["env"][self.name], self.secret)
        self.assertIsNot(sign.kwargs["env"], self.parent)
        argv = sign.args[0]
        for option in ("--ks-pass", "--key-pass"):
            self.assertEqual(argv[argv.index(option) + 1], "env:" + self.name)

    def test_debug_key_and_trial_use_only_debug_password(self):
        build_apk.create_debug_key("keytool", "fake.ks")
        self.sign(trial=True)
        keytool, sign, verify = self.run.call_args_list
        self.assertEqual(keytool.kwargs["env"][self.name], "android")
        self.assertEqual(sign.kwargs["env"][self.name], "android")
        self.assertNotIn(self.name, verify.kwargs["env"])
        argv = keytool.args[0]
        for option in ("-storepass:env", "-keypass:env"):
            self.assertEqual(argv[argv.index(option) + 1], self.name)

    def test_default_debug_fallback(self):
        with patch.object(build_apk.os, "environ", {"PATH": "fake-path"}):
            self.sign()
        sign, verify = self.run.call_args_list
        self.assertEqual(sign.kwargs["env"][self.name], "android")
        self.assertNotIn(self.name, verify.kwargs["env"])

    def test_signing_failure_keeps_secret_out_of_error(self):
        def fail(argv, **kwargs):
            self.assertEqual(kwargs["stdout"], subprocess.DEVNULL)
            self.assertEqual(kwargs["stderr"], subprocess.DEVNULL)
            raise subprocess.CalledProcessError(1, argv)

        self.run.side_effect = fail
        with self.assertRaises(subprocess.CalledProcessError) as error:
            self.sign()
        self.assertNotIn(self.secret, str(error.exception))
        self.assertEqual(self.run.call_count, 1)


if __name__ == "__main__":
    unittest.main()
