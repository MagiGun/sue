"""Run with python -B packaging/test_contributors.py. Asks nobody anything."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import contributors


def user(login, kind="User"):
    return {"login": login, "type": kind}


class Gather(unittest.TestCase):
    def test_everyone_once_and_no_programs(self):
        groups = contributors.gather(
            [user("maker"), user("dependabot[bot]", "Bot"), user("Painter")],
            [
                {"number": 9, "user": user("late")},
                {"number": 4, "user": user("early")},
                {"number": 5, "user": None},
                {"number": 6, "user": user("painter")},
            ],
            [
                {"number": 7, "user": user("late"), "pull_request": {}},
                {"number": 3, "user": user("early")},
                {"number": 2, "user": user("tester")},
                {"number": 8, "user": user("Tester")},
            ],
            [
                "Claude Opus <noreply@example.com>",
                "Some Name <123+helper@users.noreply.github.com>",
                "Written Name <private@example.com>",
            ],
        )
        self.assertEqual(
            groups,
            {
                "Code": ["maker", "Painter", "early", "late", "helper", "Written Name"],
                "Reports and ideas": ["tester"],
            },
        )

    def test_the_file_never_holds_an_address(self):
        text = contributors.write({"Code": [contributors.co_author("A B <a@b.c>")], "Empty": []})
        self.assertIn("## Code\n\n- A B\n", text)
        self.assertNotIn("@", text)
        self.assertNotIn("Empty", text)


if __name__ == "__main__":
    unittest.main()
