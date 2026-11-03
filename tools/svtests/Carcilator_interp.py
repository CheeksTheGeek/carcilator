from Carcilator_base import CarcilatorBase


class Carcilator_interp(CarcilatorBase):
    codegen_mode = 'interp'

    def __init__(self):
        super().__init__('carcilator_interp')
