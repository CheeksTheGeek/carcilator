"""python3 -I tools/bench/test_stdout_diff.py : the classifier names the Caliptra BootFSM draw and nothing else."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stdout_diff as sd  # noqa: E402

COMMON = ["SoC: Writing fuse done register", "", "CLP: ROM Flow in progress..."]
VER = ["SoC: Writing fuse done register", "", "SoC: Breakpoint not set; skipping BOOTFSM_GO step", "", "CLP: ROM Flow in progress..."]
OURS = ["SoC: Writing fuse done register", "", "SoC: Polling Flow Status...", "  >>> SoC: Ready for Fuses deasserted after polling           1 times", "",
        "SoC: Writing BootGo register", "", "CLP: ROM Flow in progress..."]


class T(unittest.TestCase):
    def test_same(self):
        self.assertEqual(sd.classify("Caliptra:default", COMMON, COMMON)[0], "same")

    def test_caliptra_breakpoint_lines_are_documented(self):
        kind, label, bad = sd.classify("Caliptra:default", OURS, VER)
        self.assertEqual((kind, bad), ("documented", []))
        self.assertIn("BootFSM_BrkPoint", label)

    def test_any_other_line_is_a_real_difference(self):
        kind, _, bad = sd.classify("Caliptra:default", OURS + ["TESTCASE FAILED"], VER)
        self.assertEqual((kind, bad), ("differs", ["TESTCASE FAILED"]))

    def test_a_wrong_value_in_a_documented_message_is_not_hidden(self):
        kind, _, bad = sd.classify("Caliptra:default", OURS[:2] + ["Hello World from VeeR EL2 ICCM   !!"], VER[:2])
        self.assertEqual(kind, "differs")

    def test_rules_are_per_design(self):
        self.assertEqual(sd.classify("Servant:serv", OURS, VER)[0], "differs")


if __name__ == "__main__":
    unittest.main()
