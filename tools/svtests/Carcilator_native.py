from Carcilator_base import CarcilatorBase


class Carcilator_native(CarcilatorBase):
    codegen_mode = 'native'

    def __init__(self):
        super().__init__('carcilator_native')
