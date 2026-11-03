# Carcilator runner for sv-tests. Modelled on Verilator.py: identical command line, same modes,
# same pass criteria (BaseRunner.is_success_returncode: rc == 0; tools/runner decides pass from
# should_fail and, for simulation, tools/logparser.parseLog). Only the executable differs, plus
# CARCILATOR_CODEGEN=native-only (no hybrid, no interpreter) or --interp.
import os
from Verilator import Verilator


class CarcilatorBase(Verilator):
    codegen_mode = 'native'  # 'native' | 'interp'

    def __init__(self, name):
        super().__init__()
        self.name = name
        # Verilator's own-name entries in compatible-runners are not used by any test (checked).
        self.executable = os.environ['CARCILATOR_BIN']
        self.submodule = ""
        self.url = "carcilator"

    def can_run(self):
        return os.path.exists(self.executable)

    def prepare_run_cb(self, tmp_dir, params):
        super().prepare_run_cb(tmp_dir, params)
        # super() built self.cmd = ['sh','scr.sh', flags...] and wrote scr.sh with
        # '<exe> "$@" || exit $?'. Patch scr.sh: env for native-only, --interp for the interpreter.
        scr = os.path.join(tmp_dir, 'scr.sh')
        with open(scr) as f:
            s = f.read()
        if self.codegen_mode == 'native':
            s = s.replace('set -x\n', 'set -x\nexport CARCILATOR_CODEGEN=native-only\n', 1)
        else:
            s = s.replace('"$@"', '--interp "$@"', 1)
        with open(scr, 'w') as f:
            f.write(s)
