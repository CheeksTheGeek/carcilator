# 02 - The Verilator AST (recon for Carcilator)

Source of truth: `/root/verilator-og-reference/src/` (V3Ast.h, V3Ast.cpp, V3AstInlines.h, V3AstNode{DType,Expr,Stmt,Other}.h,
V3AstNodes.cpp, V3Broken.cpp, V3Number.h, V3Hash.h, `astgen`). Everything here was read from that checkout; no build was run.
The catalogue in section 1 was extracted mechanically from the four `V3AstNode*.h` headers (class declarations and
`@astgen` annotations), so op slots, pointer links and fields are complete; the "meaning" is the header comment where one
exists (often truncated to its first sentences); for the ~165 concrete nodes with no header comment, a short meaning was
written by this recon from the name and usage (it is less authoritative than a header comment). Abstract bases and a few
trivial nodes may still have none.

## 0. Totals

| Item | Count |
|---|---|
| Classes under root `AstNode` (excluding the root itself) | 534 |
| Concrete (leaf, instantiable, `final`) | 496 |
| Abstract (`AstNode*`-named, `VL_NOT_FINAL`) | 38 |
| Concrete by header: Expr / Stmt / DType / Other | 271 / 81 / 32 / 112 |
| Abstract by header: Expr / Stmt / DType / Other | 19 / 7 / 3 / 9 |
| `@astgen` annotations in V3AstNodeOther.h | 67 op1, 40 op2, 20 op3, 14 op4, 38 ptr, 1 alias |
| Op slots per node | exactly 4 (op1..op4) |
| User-data slots per node | 4 (user1..user4; there is no user5 in this version) |

Hard rules enforced by `astgen`: leaf classes must NOT be named `AstNode*`; non-leaf classes MUST be; every class body must
contain `ASTGEN_MEMBERS_AstX;`; within a header, bases are declared before derived classes and in sorted hierarchy order
(this is what makes the type-id range trick below work).

Naming conventions in the Expr family (useful to port generically): suffix `D` = double (real), `N` = string, `S` = signed,
`T` = type-compare, `Case` = `===`/`!==`, `Wild` = `==?`/`!=?`; `Ovr` = shift with overflow-safe C semantics;
`Biop`/`Uniop`/`Triop`/`Quadop`/`Termop` = arity (2/1/3/4/0); `BiCom` = commutative, `BiComAsv` = commutative and associative.

## 1. Node hierarchy catalogue

Notation for every entry:

`**Name** (abs) | op slots | ptr: ... | fields: ... | meaning`

- `(abs)` marks an abstract base. Children are indented under their base. All names drop the `Ast` prefix.
- Op slot: `opN \`accessor\`:Type[mult]`. `[1]` = required single child, `[opt]` = Optional (null allowed), `[LIST]` = the
  slot heads a `next`-linked list. `Node<A|B>` = the generated code checks that the child is one of the listed legal
  subtypes. `alias` = a derived-class rename of a base-class slot (`opN alias newname`).
- `ptr:` = `@astgen ptr` non-owning cross-link members (`m_xxx`, set by passes, validated by `brokenGen`, re-pointed by
  `cloneRelinkGen` after `cloneTree`). The link is Optional unless noted.
- `fields:` = non-pointer `m_` data members (copied by the clone constructor).
- Slots inherited from an abstract base are shown on the base; the derived entry lists only what it adds.
- Abstract bases directly under `AstNode`: NodeDType, NodeExpr, NodeStmt, NodeFTask, NodeModule, NodeProcedure, NodeRange,
  NodeFile, NodeGen, NodeCoverDecl, NodeConsItem, NodeFuncCovItem. Everything under the "Other" heading below that is not one
  of those is a concrete class that derives directly from `AstNode`.

Note on expression children: nearly every expression op is `NodeExpr`. Unary ops use `op1 lhsp`, binary ops `op1 lhsp`+`op2
rhsp`, ternary add `op3 thsp`, quad add `op4 fhsp` (see NodeUniop/NodeBiop/NodeTriop/NodeQuadop entries). Every
`NodeExpr` carries a dtype (`dtypep()`), which is what gives it width/signedness.



### 1.1 DType family (V3AstNodeDType.h)

- **NodeDType** (abs) | fields: int width, int widthMin, VSigning numeric, bool generic | Ideally width() would migrate to BasicDType as that's where it makes sense, but it's currently so prevalent in the code we leave it here. No
  - **NodeArrayDType** (abs) | op1 `childDTypep`:NodeDType[opt]; op2 `rangep`:Range[opt] | ptr: refDTypep:Optional[NodeDType] | Array data type, ie "some_dtype var_name [2:0]"
    - **PackArrayDType** | Packed array data type, ie "some_dtype [2:0] var_name"
    - **UnpackArrayDType** | fields: bool isCompound | Array data type, ie "some_dtype var_name [2:0]"
  - **NodeUOrStructDType** (abs) | op1 `membersp`:MemberDType[LIST] | ptr: classOrPackagep:Optional[NodeModule] | fields: string name, string typedefName, const int uniqueNum, bool packed, bool isFourstate, bool constrainedRand, bool emitToString | A struct or union; common handling
    - **StructDType** | packed or unpacked struct type; members in membersp
    - **UnionDType** | fields: bool isSoft, bool isTagged | packed/unpacked/tagged union type
  - **AssocArrayDType** | op1 `childDTypep`:NodeDType[opt]; op2 `keyChildDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType], keyDTypep:Optional[NodeDType] | Associative array data type, ie "[some_dtype]"
  - **BasicDType** | op1 `rangep`:Range[opt] | Builtin atomic/vectored data type
  - **BracketArrayDType** | op1 `childDTypep`:NodeDType[opt]; op2 `elementsp`:Node[1] | Associative/Queue/Normal array data type, ie "[dtype_or_expr]" only for early parsing then becomes another data type
  - **CDType** | fields: string name | Raw "C" data type passed directly to output
  - **ClassRefDType** | op1 `paramsp`:Pin[LIST] | ptr: classp:Optional[Class], classOrPackagep:Optional[NodeModule] | fields: bool rawPointer | Reference to a class
  - **ConstDType** | op1 `childDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType] | const data type, ie "const some_dtype var_name [2:0]" ConstDType are removed in V3LinkLValue and become AstVar::isConst. When more generic t
  - **ConstraintRefDType** | For e.g. a reference to constraint for constraint_mode
  - **CoverCrossDType** | fields: const uint32_t dimensions, const uint32_t tuples, const uint32_t bins, const uint32_t autoBins, const uint64_t binWords, const bool dynamic | Borrowed pointer to VlCoverCrossT<...> or construction-time VlCoverCrossDyn.
  - **CoverpointDType** | fields: uint32_t hitBound | Borrowed pointer to a covergroup coverpoint runtime, 'VlCoverpointT<hitBound>*'. Follows pattern of AstQueueDType in capturing the compile-t
  - **DefImplicitDType** | op1 `childDTypep`:NodeDType[opt] | fields: string name, const int uniqueNum | For parsing enum/struct/unions that are declared with a variable rather than typedef This allows "var enum {...} a,b" to share the enum defi
  - **DynArrayDType** | op1 `childDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType] | Dynamic array data type, ie "[]"
  - **EmptyQueueDType** | For EmptyQueue
  - **EnumDType** | op1 `childDTypep`:NodeDType[opt]; op2 `itemsp`:EnumItem[LIST] | ptr: refDTypep:Optional[NodeDType] | fields: string name, string typedefName, const int uniqueNum | Parents: TYPEDEF/MODULE
  - **IfaceGenericDType** | fields: FileLine* modportFileline, string modportName | Generic interface that will be replaced with AstIfaceRefDType
  - **IfaceRefDType** | op1 `paramsp`:Pin[LIST] | ptr: ifacep:Optional[Iface], cellp:Optional[Cell], modportp:Optional[Modport] | fields: FileLine* modportFileline, string cellName, string ifaceName, string modportName, bool virtual | Reference to an interface, either for a port, or inside parent cell
  - **MemberDType** | op1 `childDTypep`:NodeDType[opt]; op3 `valuep`:Node[opt] | ptr: refDTypep:Optional[NodeDType] | fields: string name, string tag, int lsb, bool constrainedRand, VRandAttr rand | A member of a struct/union PARENT: AstNodeUOrStructDType
  - **NBACommitQueueDType** | ptr: subDTypep:NodeDType | fields: const bool partial | queue type holding pending non-blocking array-element commits (V3Delayed)
  - **ParamTypeDType** | op1 `childDTypep`:NodeDType[opt] | fields: const VVarType varType, const VFwdType fwdType, string name | Parents: MODULE A parameter type statement; much like a var or typedef
  - **ParseTypeDType** | fields: const VFwdType fwdType | Parents: VAR During parsing, this indicates the type of a parameter is a "parameter type" e.g. the data type is a container of any data type
  - **QueueDType** | op1 `childDTypep`:NodeDType[opt]; op2 `boundp`:NodeExpr[opt] | ptr: refDTypep:Optional[NodeDType] | Queue array data type, ie "[ $ ]"
  - **RefDType** | op1 `typeofp`:Node<NodeExpr|NodeDType>[opt]; op2 `classOrPackageOpp`:NodeExpr[opt]; op3 `paramsp`:Pin[LIST] | ptr: typedefp:Optional[Typedef], refDTypep:Optional[NodeDType], classOrPackagep:Optional[NodeModule] | fields: string name, const VIfaceCaptureTag* captureTagp | reference to a named type (typedef/class/package scoped); resolved to refDTypep by link/width
  - **RequireDType** | op1 `lhsp`:Node<NodeExpr|NodeDType>[opt] | dtype of a `require` placeholder used while linking parameterized refs
  - **SampleQueueDType** | op1 `childDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType] | queue dtype for sampled-value history (assertion $past/sampled)
  - **StreamDType** | Stream data type, used only as data type of stream operations Should behave like AstPackArrayDType, but it doesn't have a size
  - **UnsizedArrayDType** | op1 `childDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType] | Unsized/open-range Array data type, ie "some_dtype var_name []"
  - **VoidDType** | For e.g. a function returning void
  - **WildcardArrayDType** | op1 `childDTypep`:NodeDType[opt] | ptr: refDTypep:Optional[NodeDType] | Wildcard index type associative array data type, ie "some_dtype var_name [*]"
- **EnumItem** | op1 `rangep`:Range[opt]; op2 `valuep`:NodeExpr[opt] | fields: string name | one enumerator (name = value expr)

*(35 entries in this section, abstract and concrete)*


### 1.2 Expr family (V3AstNodeExpr.h) - includes all math/logic operators

- **NodeExpr** (abs) | An expression tree node
  - **NodeBiop** (abs) | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1] | fields: VIsCached purity | Binary expression
    - **NodeBiCom** (abs) | Binary expr with commutative properties
      - **NodeBiComAsv** (abs) | Binary expr with commutative & associative properties
        - **Add** | integer add
        - **AddD** | real add
        - **And** | bitwise AND
        - **Mul** | unsigned integer multiply
        - **MulD** | real multiply
        - **MulS** | signed integer multiply
        - **Or** | bitwise OR
        - **Xor** | bitwise XOR
      - **Eq** | == (2 or 4-state compare)
      - **EqCase** | === case equality
      - **EqD** | == on reals
      - **EqN** | == on strings
      - **EqT** | Equal (==) for data types
      - **LogEq** | <-> logical equivalence
      - **Neq** | !=
      - **NeqCase** | !== case inequality
      - **NeqD** | != on reals
      - **NeqN** | != on strings
      - **NeqT** | Not-equal (!=) for data types
    - **NodeDistBiop** (abs)
      - **DistChiSquare** | $dist_chi_square
      - **DistExponential** | $dist_exponential
      - **DistPoisson** | $dist_poisson
      - **DistT** | $dist_t
    - **NodeSel** (abs) | op1 alias `fromp`; op2 alias `bitp` | Single bit range extraction, perhaps with non-constant selection or array selection
      - **ArraySel** | select one element of a fixed unpacked array
      - **AssocSel** | select element of associative array by key
      - **WildcardSel** | select element of wildcard-index associative array
      - **WordSel** | Select a single word from a multi-word wide value
    - **NodeStream** (abs) | Verilog {rhs{lhs}} - Note rhsp() is the slice size, not the lhsp()
      - **StreamL** | Verilog {rhs{lhs}} - Note rhsp() is the slice size, not the lhsp()
      - **StreamR** | Verilog {rhs{lhs}} - Note rhsp() is the slice size, not the lhsp()
    - **NodeSystemBiopD** (abs)
      - **Atan2D** | atan2 on reals
      - **HypotD** | hypot on reals
    - **BufIf1** | lhs is enable, rhs is data to drive Note unlike the Verilog bufif1() UDP, this allows any width; each lhsp bit enables respective rhsp bit
    - **CastDynamic** | op1 alias `fromp`; op2 alias `top` | Verilog $cast used as a function Task usage of $cast is converted during parse to assert($cast(...)) lhsp() is value (we are converting FROM
    - **CompareNN** | fields: const bool ignoreCase | Verilog str.compare() and str.icompare()
    - **Concat** | If you're looking for {#{}}, see AstReplicate
    - **ConcatN** | String concatenate
    - **Div** | unsigned divide
    - **DivD** | real divide
    - **DivS** | signed divide
    - **EqWild** | Note wildcard operator rhs differs from lhs
    - **FGetS** | op1 alias `strgp`; op2 alias `filep` | $fgets
    - **FUngetC** | $ungetc
    - **GetcN** | Verilog string.getc()
    - **GetcRefN** | Verilog string[#] on the left-hand-side of assignment Spec says is of type byte (not string of single character)
    - **Gt** | > unsigned
    - **GtD** | > reals
    - **GtN** | > strings
    - **GtS** | > signed
    - **Gte** | >= unsigned
    - **GteD** | >= reals
    - **GteN** | >= strings
    - **GteS** | >= signed
    - **LogAnd** | && logical and
    - **LogIf** | -> logical implication
    - **LogOr** | || logical or
    - **Lt** | < unsigned
    - **LtD** | < reals
    - **LtN** | < strings
    - **LtS** | < signed
    - **Lte** | <= unsigned
    - **LteD** | <= reals
    - **LteN** | <= strings
    - **LteS** | <= signed
    - **ModDiv** | unsigned modulus %
    - **ModDivS** | signed modulus %
    - **NeqWild** | !=? wildcard inequality
    - **Pow** | ** unsigned
    - **PowD** | ** reals
    - **PowSS** | ** signed base, signed exponent
    - **PowSU** | ** signed base, unsigned exponent
    - **PowUS** | ** unsigned base, signed exponent
    - **Replicate** | op1 alias `srcp`; op2 alias `countp` | Also used as a "Uniop" flavor of Concat, e.g. "{a}" Verilog {rhs{lhs}} - Note rhsp() is the replicate value, not the lhsp()
    - **ReplicateN** | String replicate
    - **SAnd** | fields: const bool propertyControl | Sequence 'and' (IEEE 1800-2023 16.9.5): both operand sequences must match. Operates on match sets, not values. For boolean operands, lowered
    - **SIntersect** | Sequence 'intersect' (IEEE 1800-2023 16.9.6): both operands match with equal length. AND with a length restriction. For boolean operands, lo
    - **SOr** | Sequence 'or' (IEEE 1800-2023 16.9.7): at least one operand sequence must match. Operates on match sets, not values. For boolean operands, l
    - **SThroughout** | expr throughout seq (IEEE 1800-2023 16.9.9)
    - **SWithin** | seq1 within seq2 (IEEE 1800-2023 16.9.10)
    - **Sel** | op1 alias `fromp`; op2 alias `lsbp` | fields: VNumRange declRange, int declElWidth, int widthConst | *Resolved* (tyep checked) multiple bit range extraction. Always const width
    - **ShiftL** | << logical shift left
    - **ShiftLOvr** | Like ShiftL but checks for an over shift and returns zeros TODO: All Verilog shifts should start as these and later get demoted to AstShiftL
    - **ShiftR** | >> logical shift right
    - **ShiftROvr** | Like ShiftR but checks for an over shift and returns zeros TODO: All Verilog shifts should start as these and later get demoted to AstShiftR
    - **ShiftRS** | Shift right with sign extension, >>> operator Output data type's width determines which bit is used for sign extension
    - **ShiftRSOvr** | Shift right with sign extension, >>> operator, checks for an over shift and returns zeros Output data type's width determines which bit is u
    - **Sub** | integer subtract
    - **SubD** | real subtract
    - **URandomRange** | $urandom_range
  - **NodeCCall** (abs) | op2 `argsp`:NodeExpr[LIST] | ptr: funcp:CFunc | fields: string argTypes, bool superReference | A call of a C++ function, perhaps a AstCFunc or perhaps globally named
    - **CCall** | C++ function call
    - **CMethodCall** | op1 `fromp`:NodeExpr[1] | C++ method call
    - **CNew** | C++ new() call
  - **NodeCons** (abs) | fields: mutable bool knownConstantTree | Construct a value of an aggregate type
    - **ConsArray** | op1 `defaultp`:NodeExpr[opt]; op2 `itemsp`:private List[ConsArrayItem][1] | fields: std::map<uint64_t, AstConsArrayItem*> itemps | Construct an unpacked array value, '{value, ...}, '{index: value, default: value} If default is specified, the items may be sparse, and not 
    - **ConsAssoc** | op1 `defaultp`:NodeExpr[opt]; op2 `itemsp`:ConsAssocItem[LIST] | Construct an associative array value, '{key: value, default: value}
    - **ConsDynArray** | op1 `sizep`:NodeExpr[opt]; op2 `defaultp`:NodeExpr[opt]; op3 `itemsp`:ConsDynArrayItem[LIST] | Construct a dynamic array value, '{value, ...}, {value, array, ...}, or with 'sizep', new[size]('{index: value, default: value})
    - **ConsQueue** | op1 `itemsp`:ConsQueueItem[LIST] | Construct a queue value, '{value, ...}, {value, array, ...}
    - **ConsStruct** | op1 `itemsp`:ConsStructItem[LIST] | Construct an unpacked struct value, '{member: value, ...}
    - **ConsWildcard** | op1 `defaultp`:NodeExpr[opt]; op2 `itemsp`:ConsWildcardItem[LIST] | Construct a wildcard associative array value, '{key: value, default: value}
  - **NodeFTaskRef** (abs) | op2 `argsp`:Arg[LIST]; op3 `withp`:With[opt]; op4 `scopeNamep`:ScopeName[opt] | ptr: taskp:Optional[NodeFTask], classOrPackagep:Optional[NodeModule] | fields: string name, string dotted, string inlinedDots, bool containsGenBlock, bool pli, bool superReference, VIsCached purity | A reference to a task (or function) op1 used by some sub-types only
    - **FuncRef** | A reference to a function
    - **MethodCall** | op1 `fromp`:NodeExpr[1] | A reference to a member task (or function) Don't need the class we are extracting from, as the "fromp()"'s datatype can get us to it
    - **New** | fields: bool isImplicit, bool isScoped | New as constructor Don't need the class we are extracting from, as the "fromp()"'s datatype can get us to it
    - **TaskRef** | A reference to a task
  - **NodePreSel** (abs) | op1 `fromp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1]; op3 `thsp`:NodeExpr[opt] | fields: VIsCached purity | Something that becomes an AstSel
    - **SelBit** | op2 alias `bitp` | fields: VAccess access | Single bit range extraction, perhaps with non-constant selection or array selection Gets replaced during link with AstArraySel or AstSel
    - **SelExtract** | op2 alias `leftp`; op3 alias `rightp` | Range extraction, gets replaced with AstSel
    - **SelMinus** | op2 alias `bitp`; op3 alias `widthp` | -: range extraction, perhaps with non-constant selection Gets replaced during link with AstSel
    - **SelPlus** | op2 alias `bitp`; op3 alias `widthp` | +: range extraction, perhaps with non-constant selection Gets replaced during link with AstSel
  - **NodeQuadop** (abs) | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1]; op3 `thsp`:NodeExpr[1]; op4 `fhsp`:NodeExpr[1] | fields: VIsCached purity | 4-ary expression
    - **CountBits** | Number of bits set in vector
  - **NodeTermop** (abs) | Terminal operator -- an operator with no "inputs"
    - **InferredDisable** | implicit `disable iff` inferred from default disable
    - **Time** | fields: VTimescale timeunit | $time as integer
    - **TimeD** | fields: VTimescale timeunit | $realtime
  - **NodeTriop** (abs) | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1]; op3 `thsp`:NodeExpr[1] | fields: VIsCached purity | Ternary expression
    - **NodeDistTriop** (abs)
      - **DistErlang** | $dist_erlang
      - **DistNormal** | $dist_normal
      - **DistUniform** | $dist_uniform
    - **Cond** | op1 alias `condp`; op2 alias `thenp`; op3 alias `elsep` | ?: conditional operator (op1 cond, op2 then, op3 else)
    - **PutcN** | Verilog string.putc()
    - **SliceSel** | op1 alias `fromp` | fields: VNumRange declRange | Multiple array element extraction
    - **SubstrN** | Verilog string.substr()
  - **NodeUniop** (abs) | op1 `lhsp`:NodeExpr[1] | fields: VIsCached purity | Unary expression
    - **NodeSystemUniopD** (abs)
      - **AcosD** | acos on real
      - **AcoshD** | acosh on real
      - **AsinD** | asin on real
      - **AsinhD** | asinh on real
      - **AtanD** | atan on real
      - **AtanhD** | atanh on real
      - **CeilD** | ceil on real
      - **CosD** | cos on real
      - **CoshD** | cosh on real
      - **ExpD** | exp on real
      - **FloorD** | floor on real
      - **Log10D** | log10 on real
      - **LogD** | natural log on real
      - **SinD** | sin on real
      - **SinhD** | sinh on real
      - **SqrtD** | sqrt on real
      - **TanD** | tan on real
      - **TanhD** | tanh on real
    - **AtoN** | fields: const FmtType fmtType | string.atoi(), atobin(), atohex(), atooct(), atoireal()
    - **BitsToRealD** | $bitstoreal
    - **CCast** | fields: int size | Cast to C-based data type
    - **CLog2** | $clog2
    - **CastWrap** | A cast which has been expanded and the LHSP does all the lifting This remains until V3Width final commit pass to suppress ENUMVALUE warnings
    - **CountOnes** | Number of bits set in vector
    - **CvtPackString** | Convert to Verilator Packed String (aka verilog "string")
    - **Extend** | Expand a value into a wider entity by 0 extension.  Width is implied from nodep->width()
    - **ExtendS** | Expand a value into a wider entity by sign extension.  Width is implied from nodep->width()
    - **FEof** | $feof
    - **FGetC** | $fgetc
    - **ISToRD** | $itor where lhs is signed
    - **IToRD** | $itor where lhs is unsigned
    - **IsUnbounded** | True if is unbounded ($)
    - **IsUnknown** | True if any unknown bits
    - **LenN** | Length of a string
    - **LogNot** | fields: const bool fromProperty | ! logical not
    - **MostSetBitP1** | Most-significant set bit plus one (bit-width); 0 if value is zero
    - **NToI** | String to any-size integral
    - **Negate** | unary minus integer
    - **NegateD** | unary minus real
    - **Not** | ~ bitwise not
    - **NullCheck** | Return LHS after checking that LHS is non-null
    - **OneHot** | True if only single bit set in vector
    - **OneHot0** | True if only single bit, or no bits set in vector
    - **PostDec** | Post-decrement/subtract Children: lhsp: tree with AstVarRef to be decremented
    - **PostInc** | Post-increment/add Children: lhsp: tree with AstVarRef to be incremented
    - **PreDec** | Pre-decrement/subtract Children: lhsp: tree with AstVarRef to be decremented
    - **PreInc** | Pre-increment/add Children: lhsp: tree with AstVarRef to be incremented
    - **RToIRoundS** | Convert real to integer, with arbitrary sized output (not just "integer" format)
    - **RToIS** | $rtoi(lhs)
    - **RealToBits** | $realtobits
    - **RedAnd** | & reduction
    - **RedOr** | | reduction
    - **RedXor** | ^ reduction
    - **ResizeLValue** | Resize a LValue into a wider/narrower entity at function argument boundry Width and signness is implied from nodep->width()
    - **Signed** | $signed(lhs)
    - **TimeImport** | fields: VTimescale timeunit | Take a constant that represents a time and needs conversion based on time units
    - **ToLowerN** | string.tolower()
    - **ToStringN** | string.tostring conversion
    - **ToUpperN** | string.toupper()
    - **Unsigned** | $unsigned(lhs)
  - **NodeVarRef** (abs) | ptr: varp:Optional[Var], varScopep:Optional[VarScope], classOrPackagep:Optional[NodeModule] | fields: VAccess access | An AstVarRef or AstVarXRef
    - **VarRef** | fields: std::string name | A reference to a variable (lvalue or rvalue)
    - **VarXRef** | fields: string name, string dotted, string inlinedDots, bool containsGenBlock, bool readOnlyModport | A VarRef to something in another module before AstScope. Includes pin on a cell, as part of a ASSIGN statement to connect I/Os until AstScop
  - **AbortOn** | op1 `condp`:NodeExpr[1]; op2 `propp`:NodeExpr[1] | fields: VAbortKind kind | IEEE 1800-2023 16.12.14: accept_on/reject_on/sync_accept_on/sync_reject_on (cond) prop. The four operators share an identical AST shape and 
  - **AddrOfCFunc** | ptr: funcp:CFunc | Get address of CFunc
  - **AttrOf** | op1 `fromp`:Node<NodeExpr|NodeDType>[opt]; op2 `dimp`:NodeExpr[opt] | fields: VAttrType attrType, string name | Return a value of a attribute, for example a LSB or array LSB of a signal
  - **CExpr** | op1 `nodesp`:Node<NodeExpr|Text>[LIST] | fields: const bool pure | C expression emitted into output, with some arbitrary nodes interspersed
  - **CExprUser** | op1 `nodesp`:Node<NodeExpr|Text>[LIST] | fields: const bool pure | User '$c' or '$cpure' expression - Like AstCStmt, with text tracking and optimizations disabled.  Use AstCExpr instead, unless the text is f
  - **CFuncHard** | op1 `pinsp`:NodeExpr[LIST] | fields: VIsCached purity, VCFunction function | A call to a C++ function in the runtime library (include/verilated*) PARENTS: stmt/expr
  - **CMethodHard** | op1 `fromp`:NodeExpr[1]; op2 `pinsp`:NodeExpr[LIST]; op3 `withp`:With[opt] | fields: VCMethod method, VIsCached purity, bool usePtr | A reference to a "C" hardcoded member task (or function) PARENTS: stmt/expr
  - **CReset** | fields: const bool constructing | Reset variable at startup
  - **Cast** | op1 `fromp`:NodeExpr[1]; op2 `childDTypep`:NodeDType[opt] | Cast to appropriate data type
  - **CastParse** | op1 `lhsp`:NodeExpr[1]; op2 `dtp`:Node[1] | Cast to appropriate type, where we haven't determined yet what the data type is
  - **CastSize** | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:Const[1] | Cast to specific size; signed/twostate inherited from lower element per IEEE
  - **CellArrayRef** | op1 `selp`:NodeExpr[LIST] | fields: string name | As-of-yet unlinkable reference into an array of cells
  - **CellRef** | op1 `cellp`:Node[1]; op2 `exprp`:Node<NodeExpr|NodeDType>[1] | fields: string name | As-of-yet unlinkable reference into a cell
  - **ClassOrPackageRef** | op1 `paramsp`:Pin[LIST] | ptr: classOrPackageNodep:Optional[Node] | fields: string name | reference to a class or package used as a scope qualifier in a name
  - **Const** | fields: V3Number num | A constant
  - **ConstraintRef** | op1 `fromp`:NodeExpr[opt] | ptr: constrp:Constraint, classOrPackagep:Optional[NodeModule] | A reference to a constraint identifier
  - **CvtArrayToArray** | op1 `fromp`:NodeExpr[1] | fields: const bool reverse, const int blockSize, const int dstElementBits, const int srcElementBits | Copy/Cast from dynamic/unpacked types to dynamic/unpacked types
  - **CvtArrayToPacked** | op1 `fromp`:NodeExpr[1] | Cast from dynamic queue data type to packed array
  - **CvtPackedToArray** | op1 `fromp`:NodeExpr[1] | Cast from packed array to dynamic/unpacked queue data type
  - **CvtUnpackToQueue** | op1 `fromp`:NodeExpr[1] | Cast from unpacked array to dynamic/unpacked queue data type
  - **CvtUnpackToUnpack** | op1 `fromp`:NodeExpr[1] | Convert an unpacked array to one with the same shape but different ascending/descending direction in at least one dimension (IEEE 1800-2023 
  - **Dist** | op1 `exprp`:NodeExpr[1]; op2 `itemsp`:DistItem[LIST] | randomization `dist` constraint expression
  - **DistItem** | op1 `rangep`:NodeExpr[1]; op2 `weightp`:NodeExpr[1] | fields: bool isWhole | Constraint distribution item
  - **Dot** | op1 `lhsp`:Node<NodeExpr|NodeDType>[1]; op2 `rhsp`:Node<NodeExpr|NodeDType>[1] | fields: const bool colon | A dot separating paths in an AstVarXRef, AstFuncRef or AstTaskRef These are eliminated in the link stage
  - **EmptyQueue** | `{}` empty-queue literal
  - **EnumItemRef** | ptr: itemp:Optional[EnumItem], classOrPackagep:Optional[NodeModule] | fields: string name, string dotted, bool containsGenBlock | reference to an enumerator (resolved from a name)
  - **ExprStmt** | op1 `stmtsp`:Node[LIST]; op2 `resultp`:NodeExpr[1] | fields: bool hasResult | Perform a statement, often assignment inside an expression node, the parent gets passed the 'resultp()'. resultp is evaluated AFTER the stat
  - **FError** | op1 `filep`:NodeExpr[1]; op2 `strp`:NodeExpr[1] | $ferror
  - **FOpen** | op2 `filenamep`:NodeExpr[1]; op3 `modep`:NodeExpr[1] | $fopen (file name, mode)
  - **FOpenMcd** | op2 `filenamep`:NodeExpr[1] | $fopen multi-channel descriptor form
  - **FRead** | op1 `memp`:NodeExpr[1]; op2 `filep`:NodeExpr[1]; op3 `startp`:NodeExpr[opt]; op4 `countp`:NodeExpr[opt] | $fread
  - **FRewind** | op1 `filep`:NodeExpr[opt] | $rewind
  - **FScanF** | op1 `exprsp`:NodeExpr[LIST]; op2 `filep`:NodeExpr[opt] | fields: string text | $fscanf
  - **FSeek** | op1 `filep`:NodeExpr[1]; op2 `offset`:NodeExpr[opt]; op3 `operation`:NodeExpr[opt] | $fseek
  - **FTell** | op1 `filep`:NodeExpr[1] | $ftell
  - **Falling** | op1 `exprp`:NodeExpr[1] | Verilog $falling_gclk
  - **Fell** | op1 `exprp`:NodeExpr[1]; op2 `sentreep`:SenTree[opt] | Verilog $fell
  - **Future** | op1 `exprp`:NodeExpr[1]; op2 `sentreep`:SenTree[opt] | Verilog $future_gclk
  - **GatePin** | op1 `exprp`:NodeExpr[1]; op2 `rangep`:Range[1] | Possibly expand a gate primitive input pin value to match the range of the gate primitive
  - **GetInitialRandomSeed** | Verilog $get_initial_random_seed()
  - **Implication** | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1]; op3 `sentreep`:SenTree[opt] | fields: const bool isOverlapped, const bool isFollowedBy | Implication |-> |=> (IEEE 1800-2023 16.12.7) and followed-by #-# #=# (IEEE 1800-2023 16.12.9). Antecedent-miss is vacuous-pass for implicati
  - **Inside** | op1 `exprp`:NodeExpr[1]; op2 `itemsp`:NodeExpr[LIST] | `inside` set membership
  - **InsideRange** | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1] | range element [lo:hi] within an inside set
  - **LambdaArgRef** | fields: string name, bool index | Lambda argument usage These are not AstVarRefs because we need to be able to delete/clone lambdas during optimizations and AstVar's are pain
  - **MatchMasked** | op1 `lhsp`:NodeExpr[1]; op2 `matchp`:VarRef[1] | This is a non-source construct, created internally to represent some case statements. It is a '(mask & _) == bits' matching loop where {mask
  - **Matches** | op1 `lhsp`:NodeExpr[1]; op2 `patternp`:Node[1] | "matches" operator: "expr matches pattern"
  - **MemberSel** | op1 `fromp`:NodeExpr[1] | ptr: varp:Optional[Var] | fields: string name, VAccess access | select named member of a class/struct (resolved from Dot)
  - **NewCopy** | op1 `rhsp`:NodeExpr[1] | New as shallow copy
  - **NewDynamic** | op1 `sizep`:NodeExpr[1]; op2 `rhsp`:NodeExpr[opt] | New for dynamic array
  - **PExpr** | op1 `bodyp`:Begin[1]; op2 `finalp`:NodeStmt[opt] | Property expression
  - **ParseHolder** | A reference to something soon to replace, used in a select at parse time that needs conversion to pull the upper lvalue later
  - **ParseRef** | op1 `lhsp`:NodeExpr[opt]; op2 `ftaskrefp`:NodeFTaskRef[opt] | fields: string name | A reference to a variable, function or task We don't know which at parse time due to bison constraints The link stages will replace this wit
  - **Past** | op1 `exprp`:NodeExpr[1]; op2 `ticksp`:NodeExpr[opt]; op3 `sentreep`:SenTree[opt]; op4 `initp`:NodeExpr[opt] | Verilog $past
  - **PatMember** | op1 `lhssp`:NodeExpr[LIST]; op2 `keyp`:Node[opt]; op3 `repp`:NodeExpr[opt]; op4 `varrefp`:NodeExpr[opt] | fields: bool isDefault, bool isConcat | Verilog '{a} or '{a{b}} Parents: AstPattern Children: expression, AstPattern, replication count, decoded nodep if TEXT Expression to assign 
  - **Pattern** | op1 `childDTypep`:NodeDType[opt]; op2 `itemsp`:Node[LIST] | Verilog '{a,b,c,d...} Parents: AstNodeAssign, AstPattern, ... Children: expression, AstPattern, AstPatReplicate
  - **PatternStar** | Pattern wildcard: ".*"
  - **PatternVar** | fields: string name | Pattern variable binding: ".variable"
  - **PropAlways** | op1 `propp`:NodeExpr[1]; op2 `loBoundp`:NodeExpr[1]; op3 `hiBoundp`:NodeExpr[1] | fields: const bool isStrong | always[m:n] / s_always[m:n] (IEEE 1800-2023 16.12.11)
  - **Rand** | op1 `seedp`:NodeExpr[opt] | fields: const bool urandom | $random/$random(seed) or $urandom/$urandom(seed) Return a random number, based upon width()
  - **RandRNG** | Random used in a class using VlRNG Return a random number, based upon width()
  - **Rising** | op1 `exprp`:NodeExpr[1] | Verilog $rising_gclk
  - **Rose** | op1 `exprp`:NodeExpr[1]; op2 `sentreep`:SenTree[opt] | Verilog $rose
  - **SClocked** | op1 `sensesp`:SenItem[1]; op2 `exprp`:NodeExpr[1] | Sequence expression with an explicit leading clocking event IEEE 1800-2023 16.7: sequence_expr ::= clocking_event sequence_expr The clocking
  - **SConsRep** | op1 `exprp`:NodeExpr[1]; op2 `countp`:NodeExpr[1]; op3 `maxCountp`:NodeExpr[opt] | fields: const bool unbounded | Consecutive repetition [*N], [*N:M], [*N:$], [+], [*] (IEEE 1800-2023 16.9.2) op1 := exprp -- the repeated expression op2 := countp -- min r
  - **SEventually** | op1 `exprp`:NodeExpr[1] | s_eventually
  - **SExpr** | op1 `preExprp`:NodeExpr[opt]; op2 `delayp`:NodeStmt<Delay|Begin>[1]; op3 `exprp`:NodeExpr[1] | Sequence expression
  - **SFormatArg** | op1 `exprp`:NodeExpr[1]; op2 `namep`:NodeExpr[opt] | fields: VFormatAttr formatAttr | Information for formatting each argument to AstSFormat, used to pass to (potentially) runtime decoding of format arguments PARENT: SFormatF 
  - **SFormatF** | op1 `exprsp`:NodeExpr[LIST]; op2 `scopeNamep`:ScopeName[opt] | fields: string text, bool hidden, const char missingArgChar, VTimescale timeunit | Convert format to string, generally under an AstDisplay or AstSFormat Also used as "real" function for /*verilator sformat*/ functions exprs
  - **SGotoRep** | op1 `exprp`:NodeExpr[1]; op2 `countp`:NodeExpr[1]; op3 `maxCountp`:NodeExpr[opt] | Goto repetition: expr [-> count] or [-> count : maxCount] IEEE 1800-2023 16.9.2 op1 := exprp -- the repeated expression op2 := countp -- min
  - **SNonConsRep** | op1 `exprp`:NodeExpr[1]; op2 `countp`:NodeExpr[1]; op3 `maxCountp`:NodeExpr[opt] | Nonconsecutive repetition: expr [= count] or [= count : maxCount] IEEE 1800-2023 16.9.2 op1 := exprp -- the repeated expression op2 := count
  - **SScanF** | op1 `exprsp`:NodeExpr[LIST]; op2 `fromp`:NodeExpr[1] | fields: string text, VTimescale timeunit | $sscanf
  - **Sampled** | op1 `exprp`:Node<NodeExpr|PropSpec>[1] | Verilog $sampled
  - **ScopeName** | fields: std::string scopeAttr, std::string scopeEntr, bool dpiExport, bool selfRelative, const bool forFormat | For display %m and DPI context imports Parents:  AstSFormatF, AstNodeFTaskRef, AstNodeFTask, AstScope
  - **Stable** | op1 `exprp`:NodeExpr[1]; op2 `sentreep`:SenTree[opt] | Verilog $stable
  - **StackTraceF** | $stacktrace used as function
  - **Steady** | op1 `exprp`:NodeExpr[1] | Verilog $steady_gclk
  - **StructSel** | op1 `fromp`:NodeExpr[1] | fields: string name | Unpacked struct/union member access Parents: math|stmt Children: varref, math
  - **SysIgnore** | op1 `exprsp`:NodeExpr[LIST] | ignored system task/function call
  - **SystemF** | op1 `lhsp`:NodeExpr[1] | $system used as function
  - **TaggedExpr** | op1 `exprp`:NodeExpr[opt] | fields: string name | Tagged union expression: "tagged MemberName [expr]"
  - **TaggedPattern** | op1 `patternp`:Node[opt] | fields: string name | Tagged pattern for matches: "tagged MemberName [pattern]"
  - **TestPlusArgs** | op1 `searchp`:NodeExpr[opt] | Search expression. If nullptr then this is a $test$plusargs instead of $value$plusargs.
  - **ThisRef** | op1 `childDTypep`:ClassRefDType[opt] | Reference to 'this'.
  - **TimePrecision** | Verilog $timeprecision
  - **TimeUnit** | fields: VTimescale timeunit | $timeunit
  - **Triggered** | op1 `trigRefp`:VarRef[1] | fields: const std::vector<uint32_t> indices | True if any of the triggers at 'm_indices' are set in 'trigRefp'. Explicit form of the trigger check, so the triggers tested can be recovere
  - **Unbounded** | A $ in the parser, used for unbounded and queues Due to where is used, treated as int
  - **UnlinkedRef** | op1 `refp`:Node[1]; op2 `cellrefp`:Node[1] | fields: string name | As-of-yet unlinkable Ref
  - **Until** | op1 `lhsp`:NodeExpr[1]; op2 `rhsp`:NodeExpr[1] | fields: const bool strong, const bool overlapping | The until property expression
  - **ValuePlusArgs** | op1 `searchp`:NodeExpr[opt]; op2 `outp`:NodeExpr[1] | Search expression. If nullptr then this is a $test$plusargs instead of $value$plusargs.
  - **WithParse** | op1 `funcrefp`:NodeExpr[1]; op3 `exprsp`:NodeExpr[LIST]; op4 `constraintsp`:Node[LIST] | fields: bool restricted | In early parse, FUNC(index) WITH equation-using-index Replaced with AstWith Parents: expr|stmt Children: funcref, expr
- **Arg** | op1 `exprp`:NodeExpr[opt] | fields: std::string name | An argument to a function/task, which is either an expression, or is a placeholder for an omitted argument.
- **With** | op1 `indexArgRefp`:LambdaArgRef[1]; op2 `valueArgRefp`:LambdaArgRef[1]; op3 `exprp`:Node[LIST] | fields: bool restricted, bool validated, std::set<std::string> restrictedNames | Similar to AstArg, but this is essentially a lambda passed to a call. Not an AstNodeExpr as there is no concept of function values in Verila

*(290 entries in this section, abstract and concrete)*


### 1.3 Stmt family (V3AstNodeStmt.h)

- **NodeStmt** (abs) | Procedural statement
  - **NodeAssign** (abs) | op1 `rhsp`:NodeExpr[1]; op2 `lhsp`:NodeExpr[1]; op3 `timingControlp`:Node[opt] | Iteration is in order, and we want rhsp to be visited first (which is the execution order)
    - **Assign** | blocking procedural assignment
    - **AssignCompound** | fields: operation operation | Compound assignments (+=, -=, *=, ...)
    - **AssignCont** | Continuous procedural 'assign'.  See AstAssignW for non-procedural version.
    - **AssignDly** | non-blocking assignment (<=)
    - **AssignForce** | Procedural 'force' statement
    - **AssignW** | op4 `strengthSpecp`:StrengthSpec[opt] | Like assign, but wire/assign's in verilog, the only setting of the specified variable
  - **NodeBlock** (abs) | op1 `declsp`:Node[LIST]; op2 `stmtsp`:Node[LIST] | fields: string name, bool unnamed | A Begin/fork block Parents: statement
    - **Begin** | A 'begin'/'end' named block.
    - **Fork** | op3 `forksp`:Begin[LIST] | fields: const VJoinType joinType, bool immediateStart | A 'fork'/'join*' named block. Note that this is a strict superset of AstBegin, and it does contain AstNodeBlock::stmtsp(), which are stateme
  - **NodeCoverOrAssert** (abs) | op1 `propp`:Node[1]; op2 `sentreep`:SenTree[opt]; op4 `passsp`:Node[LIST] | fields: string name, const VAssertType userType, const VAssertDirectiveType directive, bool senFromAlways, bool immediate | Cover or Assert Parents:  {statement list}
    - **Assert** | op3 `failsp`:Node[LIST] | immediate or concurrent assert statement
    - **AssertIntrinsic** | op3 `failsp`:Node[LIST] | A $cast or other compiler inserted assert, that must run even without --assert option
    - **Cover** | op3 `coverincsp`:Node[LIST] | fields: bool isCoverSeq, bool isSeqEvent | cover statement
    - **Restrict** | restrict property statement
  - **NodeForeach** (abs) | op1 `headerp`:ForeachHeader[1]; op2 `bodyp`:Node[LIST]
    - **ConstraintForeach** | fields: bool soft | Constraint foreach statement
    - **Foreach** | foreach loop; lowered to Loop in V3Begin
  - **NodeIf** (abs) | op1 `condp`:NodeExpr[1]; op2 `thensp`:Node[LIST]; op3 `elsesp`:Node[LIST] | fields: VBranchPred branchPred, bool isBoundsCheck
    - **ConstraintIf** | if inside a randomize constraint
    - **If** | fields: bool uniquePragma, bool unique0Pragma, bool priorityPragma | if / else (cond, then, else)
  - **NodeReadWriteMem** (abs) | op1 `filenamep`:NodeExpr[1]; op2 `memp`:NodeExpr[1]; op3 `lsbp`:NodeExpr[opt]; op4 `msbp`:NodeExpr[opt] | fields: const bool isHex
    - **ReadMem** | $readmemh/$readmemb
    - **WriteMem** | $writememh/$writememb
  - **AssertCtl** | op1 `controlTypep`:NodeExpr[1]; op2 `assertTypesp`:NodeExpr[opt]; op3 `directiveTypesp`:NodeExpr[opt] | fields: VAssertCtlType ctlType, VAssertType assertTypes, VAssertDirectiveType directiveTypes | $assertoff/on/kill control
  - **Break** | break
  - **CAwait** | op1 `exprp`:NodeExpr[1] | ptr: sentreep:Optional[SenTree] | C++'s co_await. While this is an expression in C++, in Verilator it is only used with void result types and always appears in statement posi
  - **CLocalScope** | op1 `stmtsp`:Node[LIST] | Pack statements into an unnamed scope when generating C++
  - **CReturn** | op1 `lhsp`:NodeExpr[1] | C++ return from a function
  - **CStmt** | op1 `nodesp`:Node<NodeStmt|NodeExpr|Text>[LIST] | fields: const VCStmtType stmtType | C statement emitted into output, with some arbitrary nodes interspersed
  - **CStmtUser** | op1 `nodesp`:Node<NodeExpr|Text>[LIST] | fields: const bool fromDollarC | User '$c' statement, also used for handling some AstSystemCSection. Same as AstCStmt, with text tracking disabled.  Note this cannot be mode
  - **Case** | op1 `exprp`:NodeExpr[1]; op2 `itemsp`:CaseItem[LIST]; op3 `notParallelp`:Node[LIST] | fields: VCaseType caseType, bool fullPragma, bool parallelPragma, bool uniquePragma, bool unique0Pragma, bool priorityPragma | Case statement
  - **Comment** | fields: const string name, const bool showAt | Some comment to put into the output stream
  - **ConstraintBefore** | op1 `lhssp`:NodeExpr[LIST]; op2 `rhssp`:NodeExpr[LIST] | Constraint solve before item
  - **ConstraintExpr** | op1 `exprp`:NodeExpr[1] | fields: bool isDisableSoft, bool isSoft | Constraint expression
  - **ConstraintUnique** | op1 `rangesp`:Node[LIST] | Constraint unique statement
  - **Continue** | continue
  - **CoverInc** | op1 `toggleExprp`:NodeExpr[opt]; op2 `toggleCovExprp`:NodeExpr[opt] | ptr: declp:NodeCoverDecl | fields: bool isDuplicate | Coverage analysis point; increment coverage count
  - **Deassign** | op1 `lhsp`:NodeExpr[1] | Procedural 'deassign' statement
  - **Delay** | op1 `lhsp`:NodeExpr[1]; op2 `stmtsp`:Node[LIST]; op3 `rhsp`:NodeExpr[opt]; op4 `throughoutp`:NodeExpr[opt] | fields: VTimescale timeunit, const bool isCycleDelay | Delay statement
  - **Disable** | op1 `targetRefp`:NodeExpr[opt] | ptr: targetp:Optional[Node] | disable named block
  - **DisableFork** | A "disable fork" statement
  - **Display** | op1 `fmtp`:SFormatF[1]; op2 `filep`:NodeExpr[opt] | fields: VDisplayType displayType | Parents: stmtlist
  - **DumpCtl** | op1 `exprp`:NodeExpr[opt] | fields: const VDumpCtlType ctlType | $dumpon etc Parents: expr
  - **EventControl** | op1 `sentreep`:SenTree[opt]; op2 `stmtsp`:Node[LIST] | Parents: stmtlist
  - **ExecGraph** | op1 `callsp`:CCall[LIST]; op2 `maskps`:VarRef[LIST]; op3 `triggerp`:VarRef[1]; op4 `triggerCostsp`:VarRef[opt] | ptr: runfuncp:Optional[CFunc] | fields: V3Graph* const depGraphp, const string name | For parallel execution, this node contains a dependency graph. Each vertex in the graph is an ExecMTask, which includes a function that hold
  - **FClose** | op1 `filep`:NodeExpr[1] | Parents: stmtlist
  - **FFlush** | op1 `filep`:NodeExpr[opt] | Parents: stmtlist
  - **Finish** | $finish
  - **FinishFork** | $finish in fork
  - **FireEvent** | op1 `operandp`:NodeExpr[1] | fields: const bool delayed | '-> _' and '->> _' event trigger statements
  - **InitialAutomaticStmt** | op1 `stmtsp`:Node[LIST] | Automatic variable initialization in a statement position Used during early stages to record an initial initialization of a variable Moves l
  - **InitialStaticStmt** | op1 `stmtsp`:Node[LIST] | Static variable initialization in a statement position Used during early stages to record a static initialization of a variable Moves later 
  - **JumpBlock** | op1 `stmtsp`:Node[LIST] | fields: VIsCached purity | Block of code that might contain AstJumpGo statements as children, which when exectued branch to right after the referenced AstJumpBlock. As
  - **JumpGo** | ptr: blockp:JumpBlock | Branch to right after the referenced encloding AstJumpBlock Parents:  statement, including the referenced AstJumpBlock Children: none 
  - **Loop** | op1 `stmtsp`:Node[LIST]; op2 `contsp`:Node[LIST] | fields: VOptionBool unroll | An inifinite loop, used to model all source level procedural loops. Executes as: while (true) { stmtsp; // <- 'continue' inside 'stmtsp goes
  - **LoopTest** | op1 `condp`:NodeExpr[1] | ptr: loopp:Loop | The condition test inside an AstLoop. If the condition is true, execution continues after this AstLoopTest statement. If the condition is fa
  - **MonitorOff** | fields: const bool off | $monitoroff/on
  - **PExprClause** | fields: const bool pass, const bool vacuous | clause (if/else-style) inside a property expression lowering
  - **PrintTimeScale** | fields: string name, VTimescale timeunit | Parents: stmtlist
  - **RSBreak** | randsequence break
  - **RSProd** | op1 `fvarp`:Var[opt]; op2 `portsp`:Node[LIST]; op3 `rulesp`:RSRule[LIST] | fields: string name | randomsequence production, under a AstRandSequence
  - **RSProdItem** | op1 `argsp`:Arg[LIST] | ptr: prodp:Optional[RSProd] | fields: string name | randomsquence production item
  - **RSProdList** | op1 `weightp`:NodeExpr[opt]; op2 `prodsp`:Node[LIST] | fields: bool randJoin | randomsquence production list
  - **RSReturn** | randsequence return
  - **RSRule** | op1 `weightp`:NodeExpr[opt]; op2 `prodlistsp`:RSProdList[LIST]; op3 `weightStmtsp`:Node[LIST] | randomsquence rule
  - **RandCase** | op2 `itemsp`:CaseItem[LIST] | randcase statement
  - **RandSequence** | op2 `prodsp`:RSProd[LIST] | ptr: prodp:Optional[RSProd] | fields: string name, string start | randsequence statement
  - **Release** | op1 `lhsp`:NodeExpr[1] | Procedural 'release' statement
  - **Repeat** | op1 `countp`:NodeExpr[1]; op2 `stmtsp`:Node[LIST] | repeat(n) loop (lowered to Loop)
  - **Return** | op1 `lhsp`:NodeExpr[opt] | return from function/task
  - **SFormat** | op1 `fmtp`:SFormatF[1]; op2 `lhsp`:NodeExpr[1] | Parents: statement container
  - **Setuphold** | op1 `refevp`:NodeExpr[1]; op2 `dataevp`:NodeExpr[1]; op3 `delrefp`:NodeExpr[opt]; op4 `deldatap`:NodeExpr[opt] | Verilog $setuphold
  - **StackTraceT** | $stacktrace used as task
  - **StmtExpr** | op1 `exprp`:NodeExpr[1] | Expression in statement position
  - **StmtPragma** | op1 `pragp`:Pragma[1] | Pragma in statement position
  - **Stop** | fields: const bool isFatal | $stop
  - **SystemT** | op1 `lhsp`:NodeExpr[1] | $system used as task
  - **TimeFormat** | op1 `unitsp`:NodeExpr[opt]; op2 `precisionp`:NodeExpr[opt]; op3 `suffixp`:NodeExpr[opt]; op4 `widthp`:NodeExpr[opt] | Parents: stmtlist
  - **TraceDecl** | op1 `valuep`:NodeExpr[opt] | ptr: dtypeCallp:Optional[CCall], dtypeDeclp:Optional[TraceDecl] | fields: uint32_t code, uint32_t fidx, const string showname, const VNumRange bitRange, const VNumRange arrayRange, const VVarType varType, const VDirection declDirection, const bool inDtypeFunc, int codeInc | Trace point declaration Separate from AstTraceInc; as a declaration can't be deleted Parents:  {statement list} Expression being traced - Mo
  - **TraceInc** | op1 `valuep`:NodeExpr[1] | ptr: declp:TraceDecl | fields: const uint32_t baseCode, const VTraceType traceType | Trace point dump
  - **TracePopPrefix** | pop trace name prefix (V3TraceDecl)
  - **TracePushPrefix** | fields: const string prefix, const VTracePrefixType prefixType, const int left, const int right, const bool quotedPrefix | push trace name prefix (V3TraceDecl)
  - **Wait** | op1 `condp`:NodeExpr[1]; op2 `stmtsp`:Node[LIST] | wait(cond) statement
  - **WaitFork** | A "wait fork" statement
- **CaseItem** | op1 `condsp`:NodeExpr[LIST]; op2 `stmtsp`:Node[LIST] | Single item of AstCase/AstRandCase
- **ForeachHeader** | op1 `fromp`:NodeExpr[1]; op2 `elementsp`:Node<NodeExpr|Var|Empty>[LIST] | Variable reference + index enumeration "ref [id, id, id]" for a foreach statement

*(88 entries in this section, abstract and concrete)*


### 1.4 Other family (V3AstNodeOther.h) - Netlist, modules, cells, vars, scopes, CFunc, Active, SenTree, coverage, config, etc.

- **NodeConsItem** (abs) | op2 `valuep`:NodeExpr[1] | fields: mutable bool knownConstantTree | An item of an AstNodeCons, op1 used by some subclasses
  - **ConsArrayItem** | fields: const uint64_t index | An element of an AstConsArray, setting the element at the index to the value Parents: CONSARRAY
  - **ConsAssocItem** | op1 `keyp`:NodeExpr[1] | An element of an AstConsAssoc, setting the key to the value Parents: CONSASSOC
  - **ConsDynArrayItem** | op1 `keyp`:Const[opt] | An element of an AstConsDynArray: a value, an array to splice, or with sizep, the value at index 'keyp' Parents: CONSDYNARRAY
  - **ConsQueueItem** | An element of an AstConsQueue, a value or an array to splice Parents: CONSQUEUE
  - **ConsStructItem** | ptr: memberp:MemberDType | An element of an AstConsStruct, the value of a member Parents: CONSSTRUCT
  - **ConsWildcardItem** | op1 `keyp`:Const[1] | An element of an AstConsWildcard, setting the key to the value Parents: CONSWILDCARD
- **NodeCoverDecl** (abs) | ptr: dataDeclp:Optional[NodeCoverDecl] | fields: string page, string text, string hier, int binNum, int localBinNum, bool perInstance | Coverage analysis point declaration  [After V3CoverageJoin] Duplicate declaration to get data from instead
  - **CoverOtherDecl** | fields: string linescov, string fsmVar, string fsmFrom, string fsmTo, string fsmTag, int offset | Coverage analysis point declaration Used for other than toggle types of coverage
  - **CoverToggleDecl** | fields: const VNumRange range | Coverage analysis point declaration Used for toggle coverage
- **NodeFTask** (abs) | op1 `fvarp`:Node[opt]; op2 `classOrPackagep`:Node[opt]; op3 `stmtsp`:Node[LIST]; op4 `scopeNamep`:ScopeName[opt] | fields: string name, string cname, string dpiCDecl, string ifacePortName, uint64_t dpiOpenParent, VBaseOverride baseOverride, VLifetime lifetime, VIsCached purity | Output variable in functions, nullptr in tasks
  - **Func** | A function inside a module
  - **Let** | Verilog "let" statement Parents: MODULE stmtp list first item is returned StmtExpr, as Let always returns AstNodeExpr
  - **Property** | A property inside a module
  - **Sequence** | fields: bool referenced | A sequence inside a module TODO when supported might not want to be a NodeFTask
  - **Task** | A task inside a module
- **NodeFile** (abs) | op1 `tblockp`:TextBlock[opt] | fields: string name | Emitted Output file Parents:  NETLIST
  - **CFile** | fields: uint64_t complexityScore | C++ output file Parents:  NETLIST
  - **VFile** | Verilog output file Parents:  NETLIST
- **NodeFuncCovItem** (abs) | fields: string name | Base class for functional coverage items (coverpoints, crosses)
  - **CoverCross** | op1 `itemsp`:CoverpointRef[LIST]; op2 `optionsp`:CoverOption[LIST]; op3 `binsp`:Node[LIST]; op4 `iffp`:NodeExpr[opt] | covergroup cross
  - **Coverpoint** | op1 `exprp`:NodeExpr[1]; op2 `binsp`:Node[LIST]; op3 `iffp`:NodeExpr[opt]; op4 `optionsp`:CoverOption[LIST] | covergroup coverpoint
- **NodeGen** (abs) | Generate construct
  - **GenBlock** | op1 `genforp`:Node[opt]; op2 `itemsp`:Node[LIST] | fields: std::string name, const bool unnamed, const bool implied, AstDefaultDisable* defaultDisablep | Generate 'begin'
  - **GenCase** | op1 `exprp`:NodeExpr[1]; op2 `itemsp`:GenCaseItem[LIST] | Generate 'case'
  - **GenFor** | op1 `initsp`:Node[LIST]; op2 `condp`:NodeExpr[1]; op3 `incsp`:Node[LIST]; op4 `itemsp`:Node[LIST] | Generate 'for'
  - **GenIf** | op1 `condp`:NodeExpr[1]; op2 `thensp`:Node[LIST]; op3 `elsesp`:Node[LIST] | Generate 'if'
- **NodeModule** (abs) | op1 `stmtsp`:Node[LIST]; op2 `scSectionsp`:SystemCSection[LIST] | fields: string name, const string origName, string someInstanceName, string libname, int depth, int level, VLifetime lifetime, VTimescale timeunit, VOptionBool unconnectedDrive, AstDefaultDisable* defaultDisablep | A module, package, program or interface declaration; something that can live directly under the TOP, excluding $unit package stuff
  - **Class** | op4 `extendsp`:ClassExtends[LIST]; op1 alias `membersp` | ptr: classOrPackagep:Optional[ClassPackage], covergroupEnclosingClassp:Optional[Class] | fields: string dtypeNameFull, string dtypeNameShort, uint32_t declTokenNum, VBaseOverride baseOverride, bool hasRandVarsUpdate, bool covergroup, bool extended, bool interfaceClass, bool needRNG, bool useVirtualPublic, bool virtual, bool printedFrom, mutable bool dtypeNameBusy, int cgAutoBinMax | class declaration
  - **ClassPackage** | ptr: classp:Optional[Class] | The static information portion of a class (treated similarly to a package) 
  - **Iface** | fields: string dtypeNameFull, string dtypeNameShort, bool hasVirtualRef | An interface declaration
  - **Module** | fields: const bool isChecker, const bool isProgram, bool hasGenericIface | A module declaration
  - **NotFoundModule** | A missing module declaration
  - **Package** | A package declaration
  - **Primitive** | A primitive declaration
- **NodeProcedure** (abs) | op2 `stmtsp`:Node[LIST] | IEEE procedure: initial, final, always
  - **Always** | op1 `sentreep`:SenTree[opt] | fields: const VAlwaysKwd keyword | always/always_comb/_ff/_latch block (keyword in field)
  - **AlwaysObserved** | op1 `sentreep`:SenTree[opt] | Like always but Observed scheduling region
  - **AlwaysPost** | Like always but 'post' scheduled, e.g. for array NBA commits
  - **AlwaysPostponed** | Like always but Postponed scheduling region
  - **AlwaysPre** | Like always but 'pre' scheduled, e.g. for implementing NBAs
  - **AlwaysReactive** | op1 `sentreep`:SenTree[opt] | Like always but Reactive scheduling region
  - **Final** | final block
  - **Initial** | initial block
  - **InitialAutomatic** | Automatic variable initialization That is, it runs every function start, or class construction
  - **InitialStatic** | Static variable initialization That is, it runs at the beginning of simulation, before 'initial' blocks
- **NodeRange** (abs) | A range, sized or unsized
  - **BracketRange** | op1 `elementsp`:Node<NodeExpr|NodeDType>[1] | Parser only concept C-style "[lhsp]", an AstUnknownRange, QueueRange or Range, unknown until lhsp type is determined
  - **Range** | op1 `leftp`:NodeExpr[1]; op2 `rightp`:NodeExpr[1] | fields: const bool fromBracket | Range specification, for use under variables and cells
  - **UnsizedRange** | Unsized range specification, for open arrays
  - **WildcardRange** | Wildcard range specification, for wildcard index type associative arrays
- **Active** | op1 `senTreeStorep`:SenTree[opt]; op2 `stmtsp`:Node[LIST] | ptr: sentreep:Optional[SenTree] | fields: string name | Block of code with sensitivity activation Parents:  MODULE | CFUNC
- **Alias** | op1 `itemsp`:NodeExpr[LIST] | Alias construct - Used for source level net alias, and also for variable aliases internally
- **AliasScope** | op1 `rhsp`:NodeExpr[1]; op2 `lhsp`:NodeExpr[1] | Like AstAlias, but aliases two scopes instead of nets/variables
- **Bind** | op1 `cellsp`:Node[LIST] | fields: string name | Parents: MODULE Children: CELL
- **CFunc** | op1 `argsp`:Var[LIST]; op2 `varsp`:Var[LIST]; op3 `stmtsp`:Node[LIST]; op4 `scopeNamep`:ScopeName[opt] | ptr: scopep:Optional[Scope] | fields: string name, string cname, string argTypes, string ifdef, string dpiCDecl, VBoolOrUnknown isConst, int cost | C++ function Parents:  MODULE/SCOPE If adding node accessors, see below emptyBody
- **CUse** | fields: const string name, const VUseType useType | C++ use of a class or #include; indicates need of forward declaration Parents:  NODEMODULE
- **Cell** | op1 `pinsp`:Pin[LIST]; op2 `paramsp`:Pin[LIST]; op3 `rangep`:Range[LIST]; op4 `intfRefsp`:IntfRef[LIST] | ptr: modp:Optional[NodeModule] | fields: FileLine* modNameFileline, string name, string origName, string modName, int arrayIdx | A instantiation cell or interface call (don't know which until link)
- **CellInline** | fields: const std::string name, const std::string origModName | A named block flattened by V3Begin, for name resolution in V3LinkDot. Deleted by V3LinkDot::linkDotScope, after V3Scope made AstCellInlineSc
- **CellInlineScope** | fields: std::string name, const std::string origModName | A named block or inlined cell flattened into a scope, kept so it can be reported as a VPI scope. Only created with --vpi, by V3Scope for nam
- **CgOptionAssign** | op1 `valuep`:NodeExpr[1] | fields: const VCoverOptionType optType, const string name, const bool typeOption | A covergroup set of option Parents: CLASS(covergroup) or cross
- **ClassExtends** | op1 `childDTypep`:NodeDType[opt]; op2 `classOrPkgsp`:Node[opt]; op3 `argsp`:Arg[LIST] | fields: const bool isImplements, bool parameterized | class extends class name, or class implements class name Children: List of AstParseRef for packages/classes during early parse, then moves t
- **Clocking** | op1 `sentreep`:SenTree[1]; op2 `itemsp`:Node[LIST]; op3 `eventp`:Var[opt] | fields: std::string name, bool isDefault, const bool isGlobal | Parents:  MODULE Children: SENTREE, CLOCKING ITEMs, VARs
- **ClockingItem** | op1 `skewp`:NodeExpr[opt]; op2 `exprp`:NodeExpr[opt]; op3 `assignp`:Assign[opt]; op4 `varp`:Var[opt] | ptr: outputp:Optional[ClockingItem] | fields: VDirection direction | Parents:  CLOCKING Children: EXPRs, ASSIGNs, VARs
- **Config** | op1 `designp`:ConfigCell[LIST]; op2 `itemsp`:Node[LIST] | fields: std::string libname, std::string configname | Parents: NETLIST
- **ConfigCell** | fields: std::string libname, std::string cellname | Parents: CONFIGRULE
- **ConfigRule** | op1 `cellp`:Node[opt]; op2 `usep`:Node[LIST] | fields: const bool isCell | Parents: CONFIG
- **ConfigUse** | op1 `paramsp`:Pin[LIST] | fields: std::string libname, std::string cellname, const bool isConfig | Parents: CONFIGRULE
- **Constraint** | op1 `itemsp`:Node[LIST]; op2 `classOrPackagep`:Node[opt] | fields: string name, VBaseOverride baseOverride, bool isExternDef, bool isExternExplicit, bool isExternProto, bool isKwdPure, bool isStatic | Constraint
- **CoverBin** | op1 `rangesp`:Node[LIST]; op2 `iffp`:NodeExpr[opt]; op3 `arraySizep`:NodeExpr[opt]; op4 `transp`:CoverTransSet[LIST] | fields: const string name, const VCoverBinsType binsType, bool isArray, bool isWildcard | Captures data for a coverpoint 'bins' declaration
- **CoverBinsof** | op1 `pointp`:CoverpointRef[1]; op2 `rangesp`:Node[LIST] | fields: string name, const bool isNegated | A binsof selection of a coverpoint or one of its named bins
- **CoverCrossBin** | op1 `selectp`:Node[opt]; op2 `iffp`:NodeExpr[opt] | fields: const string name, const VCoverBinsType binsType | A named cross bin and its selection expression
- **CoverCrossRef** | fields: const string name | The complete bin-tuple space of the enclosing cross
- **CoverCrossSelect** | op1 `lhsp`:Node[opt]; op2 `rhsp`:Node[opt] | fields: const bool isOr | Intersection or union of two cross-bin selections
- **CoverCrossWith** | op1 `selectp`:Node[opt]; op2 `filterp`:NodeExpr[1]; op3 `varsp`:Var[LIST]; op4 `countp`:NodeExpr[opt] | The bin tuples of a cross-bin selection with enough value tuples for which a 'with' filter is true: one, or as many as a 'matches' clause gi
- **CoverOption** | op1 `valuep`:NodeExpr[1] | fields: const VCoverOptionType optType, const bool typeOption | Coverage-option assignment
- **CoverToggle** | op1 `incp`:CoverInc[1]; op2 `origp`:NodeExpr[1]; op3 `changep`:NodeExpr[1] | Toggle analysis of given signal Parents:  MODULE
- **CoverTransItem** | op1 `valuesp`:Node[LIST]; op2 `repMinp`:NodeExpr[opt]; op3 `repMaxp`:NodeExpr[opt] | fields: const VTransRepType repType | Represents a single transition item: value or value[*N] or value[->N] or value[=N]
- **CoverTransSet** | op1 `itemsp`:CoverTransItem[LIST] | Represents a transition set: value1 => value2 => value3
- **CoverWith** | op1 `subp`:Node[LIST]; op2 `filterp`:NodeExpr[1]; op3 `itemp`:Var[opt] | The values of a coverpoint bin for which a 'with' filter is true (IEEE 1800-2023 19.5.1.1), the only range list element of its AstCoverBin
- **Covergroup** | op1 `argsp`:Var[LIST]; op2 `membersp`:Node[LIST]; op3 `eventp`:SenTree[opt]; op4 `sampleArgsp`:Var[LIST] | fields: string name | Represents a covergroup declaration. V3LinkParse transforms this into an AstClass with isCovergroup==true and attaches the clocking event as
- **CoverpointRef** | op1 `exprp`:NodeExpr[opt] | fields: const string name | Reference to a coverpoint used in a cross
- **DefParam** | op1 `rhsp`:NodeExpr[1]; op2 `pathp`:NodeExpr[1] | fields: string name | A defparam assignment Parents: MODULE
- **DefaultClocking** | fields: std::string name | default clocking declaration
- **DefaultDisable** | op1 `condp`:NodeExpr[1] | default disable iff declaration
- **DpiExport** | fields: string name, string cname | We could put an AstNodeFTaskRef instead of the verilog function name, however we're not *calling* it, so that seems somehow wrong. (Probably
- **ElabDisplay** | op1 `fmtp`:SFormatF[LIST] | fields: VDisplayType displayType | Parents: stmtlist
- **Empty** | Represents something missing, e.g. a missing argument in FOREACH
- **GenCaseItem** | op1 `condsp`:NodeExpr[LIST]; op2 `itemsp`:Node[LIST] | Single item of an AstGenCase
- **Implicit** | op1 `exprsp`:Node[LIST] | Create implicit wires and do nothing else, for gates that are ignored Parents: MODULE
- **IntfRef** | fields: string name, string parentName, string baseName, string modportName | An interface reference
- **Library** | op1 `filesp`:NodeExpr[LIST]; op2 `incdirsp`:NodeExpr[LIST] | fields: std::string name | Parents: NETLIST Library declaration from lib.map file
- **Modport** | op1 `varsp`:Node[LIST] | fields: string name | A modport in an interface
- **ModportClockingRef** | ptr: clockingp:Optional[Clocking] | fields: string name | A clocking block referenced under a modport The storage for the clocking block itself is inside the interface, thus this is a reference PARE
- **ModportFTaskRef** | ptr: ftaskp:Optional[NodeFTask] | fields: string name, bool export | An import/export referenced under a modport The storage for the function itself is inside the interface/instantiator, thus this is a referen
- **ModportVarRef** | op1 `exprp`:NodeExpr[opt] | ptr: varp:Optional[Var] | fields: string name, const VDirection direction | A input/output/etc variable referenced under a modport The storage for the variable itself is inside the interface, thus this is a reference
- **Netlist** | op1 `modulesp`:NodeModule[LIST]; op2 `filesp`:NodeFile[LIST]; op3 `miscsp`:Node[LIST] | ptr: typeTablep:TypeTable, constPoolPkgp:Package, dollarUnitPkgp:Optional[Package], stdPackagep:Optional[Package], stdPackageProcessp:Optional[Class], dpiExportTriggerp:Optional[VarScope], delaySchedulerp:Optional[Var], nbaEventp:Optional[VarScope], nbaEventTriggerp:Optional[VarScope], topScopep:Optional[TopScope], stlFirstIterationp:Optional[VarScope] | fields: VTimescale timeunit, VTimescale timeprecision, std::string resolvedTopModuleName, std::vector<std::string> l2Names, bool timescaleSpecified, uint32_t nTraceCodes, std::set<AstVar*> deferredParamVarps, std::unordered_map<const AstConst*, string> constOrigParamNames, std::unordered_map<const AstNode*, const AstNodeModule*> containingModules, std::array<AstCFunc*, VEval::_ENUM_END> evalFuncps, std::array<AstCFunc*, VEval::_ENUM_END> dumpTriggersFuncps | All modules are under this single top node. Parents:   none Children:  MODULEs & CFILEs
- **PackageExport** | ptr: packagep:Optional[Package] | fields: string name, string pkgName | A package export declaration 
- **PackageExportStarStar** | A package export *::* declaration
- **PackageImport** | op1 `resolvedClassp`:ClassOrPackageRef[opt] | ptr: packagep:Optional[Package] | fields: string name, string pkgName | A package import declaration
- **Pin** | op1 `exprp`:Node<NodeExpr|NodeDType>[opt] | ptr: modVarp:Optional[Var], modPTypep:Optional[ParamTypeDType] | fields: int pinNum, string name, string paramPath, bool param, bool svDotName, bool svImplicit | A port or parameter assignment on an instantiation
- **Port** | op1 `exprp`:NodeExpr[opt] | fields: const int pinNum, const string name | A port (in/out/inout) on a module
- **Pragma** | fields: const VPragmaType pragType, const VTimescale timescale | tool pragma node (coverage_block_off, etc.)
- **PropSpec** | op1 `sensesp`:SenItem[opt]; op2 `disablep`:NodeExpr[opt]; op3 `propp`:Node[1]; op4 `matchCountp`:NodeExpr[opt] | fields: VPropStrength propStrength | A clocked property Parents:  ASSERT|COVER (property) Children: SENITEM, Properties
- **Pull** | op1 `lhsp`:NodeExpr[1] | fields: const bool direction | pullup/pulldown primitive
- **Scope** | op1 `varsp`:VarScope[LIST]; op2 `blocksp`:Node[LIST]; op3 `inlinesp`:CellInlineScope[LIST] | ptr: aboveScopep:Optional[Scope], aboveCellp:Optional[Cell], modp:NodeModule | fields: string name | A particular usage of a cell Parents: MODULE Children: NODEBLOCK
- **SenItem** | op1 `sensp`:NodeExpr[opt]; op2 `condp`:NodeExpr[opt] | fields: VEdgeType edgeType | Parents:  SENTREE
- **SenTree** | op1 `sensesp`:SenItem[LIST] | A sensitivity list
- **StrengthSpec** | fields: VStrength s0, VStrength s1 | drive strength specification
- **SystemCSection** | fields: const VSystemCSectionType sectionType, std::string text | Verilator specific "`systemc_* block". This is a "module item" containing arbitrary text that is emitted to the C++ output in various locati
- **Text** | fields: const std::string text | Represents a piece of text to be emitted into the output  Avoid using this directly, internally usually want AstCStmt::add("text") or AstCEx
- **TextBlock** | op1 `nodesp`:Node[LIST] | fields: const std::string prefix, const std::string separator, const std::string suffix | Text block emitted into output, with some arbitrary nodes interspersed
- **TopScope** | op1 `senTreesp`:SenTree[LIST]; op2 `scopep`:Scope[1] | A singleton, held under the top level AstModule. Holds the top level AstScope, and after V3ActiveTop, the global list of AstSenTrees (list o
- **TypeTable** | op1 `typesp`:NodeDType[LIST] | ptr: constraintRefp:Optional[ConstraintRefDType], emptyQueuep:Optional[EmptyQueueDType], queueIndexp:Optional[QueueDType], streamp:Optional[StreamDType], voidp:Optional[VoidDType] | fields: DetailedMap detailedMap | Container for hash of standard data types
- **Typedef** | op1 `childDTypep`:NodeDType[opt]; op4 `attrsp`:Node[LIST] | fields: string name, string tag, uint32_t declTokenNum, bool attrPublic | typedef declaration
- **TypedefFwd** | fields: string name, const VFwdType fwdType | Forward declaration of a type; stripped after netlist parsing is complete
- **UdpTable** | op1 `linesp`:UdpTableLine[LIST] | UDP truth table
- **UdpTableLine** | op1 `iFieldsp`:UdpTableLineVal[LIST]; op2 `oFieldsp`:UdpTableLineVal[LIST] | fields: const bool udpIsCombo | one UDP table row
- **UdpTableLineVal** | fields: string text | one UDP table row value/symbol
- **Var** | op1 `childDTypep`:NodeDType[opt]; op2 `delayp`:Delay[opt]; op3 `valuep`:Node<NodeExpr|NodeDType>[opt]; op4 `attrsp`:Node[LIST] | ptr: sensIfacep:Optional[Iface] | fields: string name, string origName, string tag, VVarType varType, VDirection direction, VDirection declDirection, VLifetime lifetime, VRandAttr rand, int pinNum, int libInoutId | A variable (in/out/wire/reg/param) inside a module 
- **VarScope** | ptr: scopep:Optional[Scope], varp:Optional[Var] | A particular scoped usage of a variable That is, as a module is used under multiple cells, we get a different varscope for each var in the m

*(121 entries in this section, abstract and concrete)*


## 2. Core mechanics

### 2.1 Node layout, op slots, sibling lists

`AstNode` field order (relied on by the prefetch macros): `m_nextp, m_backp, m_op1p..m_op4p, m_iterpp (AstNode**), m_type
(VNType, 2 bytes), m_flags{didWidth,doingWidth,protect}, m_brokenState (u8), m_cloneCnt, m_dtypep, m_headtailp, m_fileline,
m_editCount (debug only), m_clonep, m_user1u..m_user4u + m_userNCnt generation counters`. About 150 bytes per node including the vtable pointer.

- **Op slot = list head.** Each `m_opNp` points to the FIRST node of a singly linked list chained through `m_nextp`. A
  "single" child is just a list of length one that the generated accessor asserts has no `nextp`. So *every* op slot can
  physically hold a list; the astgen annotation (`[1]`, `[opt]`, `[LIST]`) is the contract.
- **Required** (`op1 := x : AstFoo`) = non-null, single. **Optional** = null or single. **List** = zero or more, with generated
  `xp()` (head), `addXp(n)` (append), `prependX(n)` (prepend). Setters assert the slot is empty and the new node is
  unlinked with no `nextp`.
- **`m_backp`** = parent (when the node is a slot head: parent's `opN`) or previous sibling (when reached through `nextp`).
  `prevp()` = `backp` if `backp->nextp == this`. `abovep()` walks back to the parent.
- **`m_headtailp`** = set only on the head (points to tail) and the tail (points to head); null in the middle; a lone node
  points at itself. This gives O(1) `addNext` / `lastp()`. `addNext(nodep, newp)` appends via headtailp; `addNextHere` inserts
  after `this`; `addHereThisAsNext` inserts before `this`.
- **Ownership is strictly tree**: a node reachable twice trips V3Broken ("already in tree at another location").
  Cross-links that are not ownership (`dtypep`, every `@astgen ptr`) are raw pointers validated by `brokeExists()`.
- **Type tests** (`VN_IS`, `VN_CAST`, `VN_AS` asserting, `VN_DBG_AS` debug-only): leaf tests compare `m_type`; abstract tests
  are `typeIdMin <= m_type <= typeIdMax` because astgen numbers leaves in hierarchy order. static_asserts reject impossible
  casts at compile time.

### 2.2 dtype, width, signedness, fileline

- `m_dtypep` is a plain non-owning link to an `AstNodeDType` (all dtypes live in `AstNetlist::typeTablep()` or as child nodes of
  declarations). `width()`, `widthMin()`, `isSigned()`, `isDouble()`, `isString()`, `isQuad()`, `isWide()` all delegate to
  `dtypep()`; a null dtype reads as width 0 and `V3Broken` (with `assertDTypesResolved`, set after V3Width) requires every
  `NodeExpr` to have one.
- `AstNodeDType` stores `m_width`, `m_widthMin` (min implementation width when unsized; `widthMin()` returns width if 0),
  `m_numeric` (VSigning: UNSIGNED/SIGNED/NOSIGN) and `m_generic` (globally shared, do not GC). These are part of the
  `AstTypeTable::Key`, so mutating them (`widthForce`) requires clearing the table cache.
- Setting dtype: `dtypeFrom(other)`, `dtypeSetBit/Logic/Double/Int/String/UInt32/UInt64/Time/Void/EmptyQueue/Stream`,
  `dtypeChgWidth/Signed`, `dtypeSetLogicSized(w, VSigning)`. Lookup: `findLogicDType(width,widthMin,VSigning)`,
  `findBitDType`, `findLogic2StateDType`, `findBitRangeDType(VNumRange,..)`, `findBasicDType(VBasicDTypeKwd)`,
  `findInsertSameDType`. All route through `AstTypeTable`, which interns `AstBasicDType` in a
  `std::map<VBasicTypeKey, AstBasicDType*>` keyed on (kwd, width, widthMin, signing, range) plus an array
  `m_basicps[VBasicDTypeKwd::_ENUM_MAX]` for the plain kinds, and singleton ptrs for void / empty-queue / queue-index /
  stream / constraint-ref dtypes. Other (struct/array/ref) dtypes are appended to `typesp` un-interned.
- dtype chasing helpers on `NodeDType`: `skipRefp()` (through Member/ParamType/Ref/Const/Enum), `skipRefToConstp`,
  `skipRefToEnump`, `skipRefToNonRefp`, `basicp()`, `elemDTypep`, `subDTypep`, `similarDType`, `isFourstate`,
  `widthAlignBytes/widthTotalBytes`, `cType()` (used by EmitC), `isCompound`, `isDynamicallySized`. A `RefDType`/`ParseTypeDType`
  pair of fields (`childDTypep` op slot pre-width, `m_refDTypep` ptr post-width) is the standard idiom; `getChildDTypep()`
  exposes the parser-only child; `broken()` demands exactly one of them is set.
- `m_fileline` is a `FileLine*` (interned, 1 per source position, shared by all nodes created from that location; carries
  filename/line/column range and the per-line lint/warning-enable bitset). Every node constructor takes one; clones share it.
- Flags: `didWidth`/`doingWidth` guard V3Width's recursion; `protect` marks names to hide under `--protect-ids`.
- Statics on `V3Global` that gate checks: `widthMinUsage` (MATCHES_WIDTH vs VERILOG_WIDTH, enables the `width==widthMin`
  assertion), `assertDTypesResolved`, `assertScoped`, `rootp()` (the `AstNetlist`).

### 2.3 User data (user1..user4) and the InUse discipline

Each node has four scratch cells `m_userNu` (a `VNUser` union of void*/uint64, with an optional std::variant checking mode
`VL_USER_TYPE_CHECKS`) plus a generation counter `m_userNCnt`. A global `s_userNCntGbl` holds the current generation.

- A pass declares `const VNUser1InUse m_inuser1;` (RAII). Constructor: asserts no other guard for N is live, marks busy, bumps
  the global generation. Destructor: bumps again. A read of `userN()` on a node whose `m_userNCnt != global` returns 0/null,
  so *all* userN of the whole tree are cleared in O(1). Writes stamp the node with the current generation.
- Accessors: `userN()`, `userNp()`, `userNu()`, `userNInc/Or/SetOnce`, `userNClearTree()`. A pass that wants to
  keep data across a sub-traversal must pick a free N; nesting the same N is an assertion failure. Which N a visitor owns is
  documented per pass ("// STATE ... AstNode::user1() -> ..." header comment) - a porting checklist item.
- `AstUserNAllocator<T_Node, T_Data>` (V3AstUserAllocator.h) wraps the slot to hold a `T_Data` per node: storage is a
  `std::deque<T_Data>`, the slot stores the pointer, `operator()(nodep)` creates on demand, `tryGet` doesn't. Its constructor
  checks the InUse guard is live (`VNUserNInUse::check`).
- Two passes may use the same N sequentially but never overlapped; passes that call into other passes (e.g. V3Const from
  within another visitor) rely on those callees using different N or none. Violations are only caught by the assertion in
  the InUse constructor.

### 2.4 clone / cloneTree

- `cloneTree(cloneNext)` = `cloneClearTree()` (bump global `s_cloneCntGbl`), recursive `clone()` (copy constructor of the leaf class,
  which copies fields but not links) of the op lists, with `m_clonep` set on both original and copy (valid only while
  `m_cloneCnt == global`). Then `cloneRelinkTree()`: for each cloned node, fix `m_dtypep` and every generated `ptr` member (via
  `cloneRelinkGen`) to the clone if the target node was inside the cloned tree (target's clonep valid), else leave the original;
  then virtual `cloneRelink()` for hand-written extra fixups. `AstNetlist` and `AstTypeTable` are not cloneable (`V3ERROR_NA`).
- `cloneTreePure` additionally runs `purityCheck` (warns SIDEEFFECT if the tree has impure calls).
- Fields that are "ownership bookkeeping" (e.g. `m_hasOrigParamName` in AstConst, side-table in the Netlist) are NOT copied.

### 2.5 Editing: unlink, replace, relinker, iterator fixup, deletion

- `unlinkFrBack(VNRelinker* = nullptr)`: removes this one node from its list/slot; the siblings close up. The relinker records
  (backp, which link: NEXT/OP1..OP4, `m_iterpp`). `unlinkFrBackWithNext` removes the node *and all following siblings*.
- `relink(VNRelinker*)` re-inserts; if the target slot is occupied (op1..4 slot, not NEXT) the old content is appended after
  the newly inserted list. `replaceWith(newp)` = unlink + relink in one step; `replaceWithKeepDType` copies dtype first.
- **Iterator fixup**: while a visitor iterates a list it keeps a local `AstNode* niterp`; the node records its address in
  `m_iterpp`. With no relinker (plain unlink), the cursor advances to the removed node's `nextp`. With a relinker, the cursor is nulled and,
  on relink, restored to point at the NEW node, so the replacement is itself visited next. This is the mechanism that makes in-place
  rewrites during traversal safe; the Rust IR must replicate it (see 3.5).
- `deleteTree()` = depth-first, follows `nextp`, requires `!backp()`; `deleteNode()` poisons pointers (`VN_DELETED`=0x1).
  `VNDeleter::pushDeletep(nodep)` defers deletion to the end of a pass (nodes may still be referenced during the pass).
- `editCountInc()` on every structural edit (add/unlink/replace/relink) and on `dtypep` change: bumps global `s_editCntGbl`
  (+ per-node `m_editCount` in debug builds). `editCountLast()/editCountSetLast()` let a pass loop until fixpoint ("did the
  last V3Const iteration change anything"). In debug builds an edit also clears all `VIsCached` purity caches.

### 2.6 Visitors, iterators, foreach

- `VNVisitorConst` / `VNVisitor` (V3Ast.h): generated `virtual void visit(AstX*)` for all 535 types; each default
  implementation calls `visit(AstSuper*)` up to the abstract bases and finally the pure-virtual `visit(AstNode*)`. A pass
  overrides only what it cares about; typical `visit(AstNode* nodep) override { iterateChildren(nodep); }`. Because the
  chain goes leaf -> abstract bases, overriding `visit(AstNodeExpr*)` catches all expressions not otherwise handled.
- `iterateChildren(nodep)` visits op1, op2, op3, op4 in order, each as a full `next` list (`iterateAndNext`);
  `iterateChildrenBackwards` reverses the lists; `iterateChildrenConst` / `iterateAndNextConstNull` for const visitors
  (no edits supported); `iterateAndNextNull`; `iterateSubtreeReturnEdits(nodep)` iterates a detached subtree, returning the
  possibly replaced root (wraps it in a temporary `AstBegin "[EditWrapper]"`).
- Non-visitor traversals: `nodep->foreach<T>(f)`, `foreachAndNext<T>`, `exists<T>(pred)`, `forall<T>(pred)`,
  `existsAndNext`: non-recursive pre-order walks with an explicit stack and prefetching, pushing op4..op1 so op1 is visited
  first. They prune using `mayBeUnder<T>()`/`isLeaf<T>()` specialisations (e.g. never descend into AstCell,
  AstNodeAssign for some T, AstVarScope, AstActive, AstScope, AstSenTree, AstExecGraph; VarRef/VarXRef are leaves).
  `nodeCount()`, `isLargerThan(n)`.
- Structural equality: `sameTree` (per-node virtual `sameNode`/`isSame`), `V3Hasher`-based hashing (cached in user4, see 2.10), `VNRef<T>` + `std::hash`/`equal_to` for sets keyed on structure (used by V3Subst,
  V3Gate dedup, V3Const).
- Per-node virtual predicates many passes depend on: `isPure`, `isGateOptimizable`, `isGateDedupable`, `isPredictOptimizable`,
  `isExprCoverageEligible`, `isOutputter`, `isTimingControl`, `isBrancher`, `isUnlikely`, `isSystemFunc`, `instrCount`
  (INSTR_COUNT_* cost model), `hasDType`, `maybePointedTo`, `undead`, `broken()`, `sameNode`, `name()/origName()/tag()`.

### 2.7 Broken checks, V3Broken

`V3Broken::brokenAll(AstNetlist*)` runs between passes (`v3Global.dumpCheckGlobalTree` / `-debug-check`):
1. Walk the whole tree stamping each node with the current generation in `m_brokenState` (low 7 bits, 1..127 wrapping;
   top bit = "under" marker); seeing a node twice is an error ("already in tree at another location"). Nodes with
   `maybePointedTo()` (dtypes, modules, Var, VarScope, Scope, CFunc, ...) go in the `linkable` set.
2. A second visitor calls per-node `brokenGen()` (generated: every `@astgen ptr` target must satisfy `brokeExists()` = linkable or
   stamped this generation, with legal-type check; every op child's legal type) plus hand-written `broken()` overrides
   (`BROKEN_RTN(cond)` macros), `checkIter()`, and `dtypep()->brokeExists()`.
3. Extra semantic checks: assignment LHS must have write VarRefs; VarRef must have `varScopep` once `assertScoped` (and
   `classOrPackagep` null post-V3Scope); CFunc name uniqueness per module and locals inside the func scope; DPI/library call
   arg access (`checkArgRefs`: r/w/m); no nested CFunc; with `assertDTypesResolved` no `childDTypep` remains and
   `width==widthMin` if MATCHES_WIDTH.
4. `checkTree`/`checkTreeIter` validates backlinks and each node's arity against the generated `VNTypeInfo` table (name, 4
   op kinds in {UNUSED, USED, LIST, OPTIONAL}, op names, sizeof): UNUSED slots must be null, USED non-null single, LIST
   consistent head/tail, OPTIONAL. `--debug-width` adds `widthMismatch`.
5. `V3ConstPool::broken`, optional leak check (`VL_LEAK_CHECKS`), generation `inc()`.

### 2.8 Generated code (astgen) - what it produces

`astgen` (Python, ~1500 lines) parses the four headers' `//` annotations and emits:
`V3Ast__gen_type_enum.h` (VNType, typeId per leaf, min/max per abstract), `V3Ast__gen_type_tests.h` (privateTypeTest<T>),
`V3Ast__gen_visitor_decls.h`, `V3Ast__gen_macros.h` (ASTGEN_MEMBERS_* with all op accessors/setters, typed
`cloneTree`/`unlinkFrBack`/`addNext`, `accept`, `clone`, ptr member declarations), per-class impl:
`brokenGen`, `wouldBreakGen`, `cloneRelinkGen`, `foreachLink`, JSON dump, `VNTypeInfo` table, `yystype` for the parser, DFG
vertex classes for nodes marked `@astgen makeDfgVertex` and the TREEOP/`TREE_SKIP_VISIT` tables used by V3Const.

### 2.9 V3Number (4-state constants)

- Storage `V3NumberData`: array of 32-bit `ValueAndX{m_value, m_valueX}` words. Per-bit code (value,X): 00 = 0, 10 = 1,
  01 = z, 11 = x. Types: UNINITIALIZED, LOGIC, DOUBLE (64-bit inline), STRING (std::string in a union). Small-buffer: up to
  `MAX_INLINE_WIDTH` bits inline (>= 2 words, typically 4), above that a `std::vector<ValueAndX>`.
- Flags: `m_sized, m_signed, m_is1Step, m_isNull, m_fromString, m_autoExtend`. Also `m_nodep`/`m_fileline` for error
  reporting. A V3Number is also embedded in `AstConst` (`m_num`) - that is the only way constants exist in the AST
  (no separate literal node kinds; `AstConst` covers bit vectors, reals, strings, `null`, `1step`).
- API shape: operations are `V3Number& opXxx(const V3Number& lhs[, rhs])` that write the result into `*this` after
  `setLogic/width` init: opAdd/Sub/Mul(S)/Div(S)/ModDiv(S)/Pow*(SS,SU,US), opAnd/Or/Xor/Not/Negate, opShiftL/R/RS, opEq/Neq/
  Gt/Gte/Lt/Lte(S), opCaseEq/Neq, opWildEq/Neq, opConcat, opRepl, opStreamL/R, opSel/opSelInto, opExtendS/XZ, opRed*,
  opCountOnes/OneHot/OneHot0, opCLog2, opIsUnknown, opBufIf1, double and string families. Queries `bitIs0/1/X/Z/XZ`,
  `isEqZero/NeqZero/EqOne/EqAllOnes/AnyX/AnyXZ/FourState/Negative`, `setBit(bit,'0'|'1'|'x'|'z')`, `toUInt/toSInt/toUQuad`,
  `ascii()`, `displayed(fmt)`. Bits past `width` are not sign-extended by `bitIs`; `bitIsExtend` does.
- These are the *definition* of constant-folding semantics (V3Const, V3Simulate, V3Table), so the Rust port should port
  V3Number verbatim as its own crate; it has no AST dependency apart from error reporting.

### 2.10 V3Hash / V3Hasher

`V3Hash`: 32-bit value; `combine(a,b) = a ^ (b + 0x9e3779b9 + (a<<6) + (a>>2))` (boost-style); ctors for uint32/uint64/string/
double/pointer; `operator+` combines. `V3Hasher` computes a structural hash per node via a visitor (`V3Hasher` owns a `VNUser4InUse` and caches each node's hash in **user4**, 0 is an illegal hash;
`rehash()` recomputes one node reusing children; `V3Hasher::uncachedHash()` is the static no-cache form - so hashing
and any other user4 user cannot overlap); this feeds `sameTree` buckets, `V3DupFinder` (hash multimap used by V3Gate/V3Const/V3Subst) and `VNRef`.



## 3. Rust IR proposal

### 3.1 Requirements distilled from the C++

1. ~500 leaf node kinds, ~38 abstract groups; passes dispatch on both (leaf `visit` and group `visit` fall-through).
2. Heterogeneous intrusive tree with 4 child slots, each a possible list, plus `dtypep` and ~38+ `ptr` cross-links that point
   *anywhere* (Var, Scope, CFunc, dtypes, modules). Ownership tree + non-owning links = classic graph-in-arena problem.
3. Passes mutate while iterating (replace the node being visited, delete the next sibling, insert before/after).
4. Cheap per-pass scratch per node (user1-4), O(1) global clear.
5. Structural clone with intra-tree pointer remapping.
6. Lots of cheap upward queries (`backp`, `abovep`, `findParentModule`) and sibling queries (`nextp`, `prevp`, `lastp`).
7. Whole-tree sanity checks between passes (V3Broken) - essential for a port, since many bugs surface as dangling links.

### 3.2 Options

| | A. Arena + typed ids + generated kind enum (recommended) | B. Enum-of-structs with `Box` children | C. `Rc<RefCell<..>>` graph | D. One struct per kind, `dyn Node` arena |
|---|---|---|---|---|
| Ownership tree | ids into one `Vec` slab; tree implied by op/next fields | native, but cross-links need ids or raw ptrs anyway | refcounts; cycles via Weak | same as A with vtable |
| Mutation during iteration | cursor + id; easy | borrow checker fights every "replace self" | runtime borrow panics | like A |
| Cross-links (`ptr`) | `Option<NodeId>` + broken check | not expressible without ids | `Weak` | ids |
| Sibling lists / backp | explicit `next/prev/parent` ids, O(1) tail | `Vec<Node>` children (loses list API fidelity) | explicit | explicit |
| user1-4 | side tables indexed by id | needs a node id anyway | field in node | side tables |
| Memory | 4 B ids; one allocation | many allocations | 16+ B per Rc + counts | vtable + alloc |
| Port fidelity | highest (1:1 with `AstNode`) | low (list semantics, iterator fixup lost) | medium | medium |
| Compile time | one big generated crate | one huge recursive enum | moderate | slow (dyn + many impls) |

Recommendation: **A**. It is the only option that reproduces `m_nextp/m_backp/m_headtailp/replaceWith/m_iterpp` semantics
faithfully, which is what every ported pass (V3Const's 1000+ TREEOP rules, V3Width, V3Order, V3Sched...) assumes.

### 3.3 Data layout for option A

```rust
#[derive(Copy, Clone, Eq, PartialEq, Hash)] pub struct NodeId(NonZeroU32);          // untyped
#[derive(Copy, Clone)] pub struct Id<K>(NodeId, PhantomData<K>);                    // typed view, e.g. Id<VarRef>
pub struct Ast {
    hdr:   Vec<Hdr>,        // fixed-size SoA part, index = NodeId
    body:  Vec<Body>,       // per-kind payload (see below), same index
    free:  Vec<NodeId>,     // free list (deleteTree), generation-checked in debug
    ...
}
#[repr(C)] pub struct Hdr {                // 40 bytes
    kind: NodeKind,        // u16, generated, leaves numbered in hierarchy order (same trick as VNType)
    flags: u8, broken_gen: u8,
    next: Option<NodeId>, back: Option<NodeId>, headtail: Option<NodeId>,
    op: [Option<NodeId>; 4],
    dtype: Option<NodeId>, fileline: FileLineId,
}
```

- `NodeKind` is a `#[repr(u16)]` enum of the 496 leaves. Abstract groups are `const fn` ranges
  (`NodeKind::is_node_expr(k) = (EXPR_MIN..=EXPR_MAX).contains(&(k as u16))`) exactly like typeIdMin/Max.
- Body: either (i) a generated `enum Body { Var(VarData), VarRef(VarRefData), ... }` (size = largest payload; most payloads
  are tiny; a few heavy ones - Netlist, Var, Class, Cell, CFunc - are boxed or kept in per-kind side arenas), or (ii) per-kind
  arenas `Vec<VarData>` with the header storing `payload_idx`. (ii) is the memory-friendly choice (a `VarRef` does not pay for a
  `Netlist`); (i) is simpler. Start with (i) + `Box` for the ~10 fat kinds and measure; hide the choice behind
  generated accessors so it can change.
- `Id<K>` typed handles: generated accessors return `Id<Var>` etc., `ast.get(id) -> &VarData`, checked downcast
  `ast.cast::<VarRef>(id) -> Option<Id<VarRef>>` (compares kind; for groups `cast_group::<NodeExpr>`). Typed ids give most of what
  `VN_AS` + generated op-type legality checks gave, at compile time; `Id<NodeExpr>` is a zero-cost newtype that any expression
  id converts into via a generated `Upcast` (sealed trait) so signatures stay as precise as the C++.
- Op slots: generated accessor per slot (`ast.lhsp(id) -> Id<NodeExpr>`, `ast.stmtsp(id) -> Option<Id<NodeStmt>>`,
  `ast.set_lhsp(id, new)`, `ast.add_stmtsp(id, new)`), enforcing Required/Optional/List arity and the legal-subtype set from the
  annotation (debug_assert or typed args). Lists are the intrusive `next/prev/headtail` chain, **not** `Vec<NodeId>`, because
  passes rely on O(1) unlink-in-place, `addNextHere`, `abovep`, and pointer stability of the siblings' ids.
- Raw `ptr` members (`m_varp`, `m_scopep`, ...) are `Option<Id<K>>` fields in the payload; generated `broken()` and
  `clone_relink()` use the same node spec that declares them. Deleting a node leaves a tombstone (kind = `Deleted`, id on
  the free list) and `broken()` flags dangling ids in debug builds - matching `VN_DELETED` poison.

### 3.4 User data

Do NOT reproduce `user1..4` as fields. Provide:

```rust
pub struct UserMap<T> { gen: u32, data: Vec<(u32 /*gen stamp*/, T)> }   // indexed by NodeId
let _g = ast.user1_in_use::<VarInfo>();     // typed RAII guard; panics if slot 1 already live
let slot = ast.user1(id);                  // Option<&T>/&mut T, lazily default-initialised, O(1) clear via gen bump
```

- Keep the **numbered slots and the InUse discipline** (a 4-element array of generation counters in `Ast`, each guarded by a
  RAII object whose `Drop` bumps the generation). This preserves the "which pass owns which N" invariants and the
  O(1) tree-wide clear, and lets cross-pass calls (V3Const from other passes) fail loudly when they collide.
- The *value type* is per-use (`UserMap<T>`), not a union - removes the `VNUser` void*/uint64 confusion and the
  `AstUserNAllocator` deque. Storage can be a plain `Vec<T>` that grows with the arena, each entry stamped with the slot's
  generation; node ids are dense so this is cache-friendly and costs nothing for nodes that don't use it.
- Many passes only need a hash map keyed by node (e.g. visiting a small subset); allow `FxHashMap<NodeId,T>` for those. The
  decision per pass should be mechanical from the C++ ("NODE STATE" comment at the top of each visitor).
- `user4` is also used by the hasher cache: expose `ast.hash(id)` as a first-class cache with its own invalidate-on-edit
  rather than burning a slot.

### 3.5 Visitors, mutation, iterator fixup

- Trait `Visitor` generated from the node spec: `fn visit_<kind>(&mut self, ast: &mut Ast, id: Id<Kind>)` with default
  bodies chaining leaf -> parent group -> `visit_node`, mirroring the C++ default chain. 535 methods; default methods cost
  nothing unless overridden. Provide `iterate_children(ast, id)`, `iterate_and_next(ast, id)`, const variants (`&Ast`).
- The pass takes `&mut self` plus `&mut Ast` as parameters (not storing the arena in the visitor), avoiding self-borrow
  problems; passes keep their own state in `self`.
- Iterator fixup: implement the `m_iterpp` semantics with an explicit `Cursor { cur: Option<NodeId> }` kept in the arena's
  "active iterator" stack (the header stores nothing). `unlink`/`replace_with` consult the stack: if the removed node is the
  current element of any active cursor (check innermost-first; normally 1-3 live cursors), advance or retarget it. This
  replaces the per-node `m_iterpp` field (saving 8 B/node) with a tiny stack; semantic equivalence is testable.
- `replace_with(old, new)`, `unlink(id) -> Relinker`, `relink(Relinker, id)`, `add_next(list_head, new)`,
  `add_next_here`, `add_here_this_as_next`, `delete_tree`, `push_deletep` (deferred delete list) mirror the C++ API
  one-for-one so ported rules read the same.
- Non-recursive `foreach::<K>` family: iterator adaptor over ids using the same explicit stack and prune tables
  (`may_be_under`/`is_leaf` generated or hand tuned).
- Because a visitor mutates the arena while holding ids, aliasing rules are trivially satisfied (ids are Copy); the only
  hazard is stale ids, which debug generation checks catch.

### 3.6 Clone

`ast.clone_tree(id, clone_next: bool) -> Id<..>`: allocate with the same shape, build `old->new` in a scratch `Vec<Option<NodeId>>`
(indexed by NodeId, cleared by generation bump), then a second pass remaps `dtype` and every `ptr` field if the target has
a mapping. Generated per kind from the same spec as `cloneRelinkGen`; non-cloneable kinds (`Netlist`, `TypeTable`) assert.

### 3.7 Code generation of node definitions (astgen equivalent)

Single source of truth: a **node spec** (checked in, human-edited). Suggested format: a Rust-syntax-ish DSL in a `.rs`-free
text file `nodes.spec`, or RON/TOML:

```
node Var : Node {                      # concrete
  op1 child_dtypep: Optional<NodeDType>
  op2 delayp:       Optional<Delay>
  op3 valuep:       Optional<NodeExpr|NodeDType>
  op4 attrsp:       List<Node>
  ptr sensiface_p:  Optional<Iface>
  field name: String, orig_name: String, var_type: VVarType, direction: VDirection ...
  flags dfg_vertex
}
abstract NodeBiop : NodeExpr { op1 lhsp: NodeExpr  op2 rhsp: NodeExpr  field purity: VIsCached }
```

The spec for the first cut can be **generated mechanically from the C++ headers**: the extractor used for this document
(`ext.py`: parses `class AstX : public AstY` + `@astgen` lines + `m_` fields) already yields 534 classes with all op slots,
ptr links and field lists, so the initial `nodes.spec` can be bootstrapped, then hand-reviewed and checked in as the Rust-owned
source of truth. Hand-written C++ behaviour (virtual predicates, `sameNode`, `broken()` extras, constructors that compute
dtypes) is ported by hand into `impl` blocks that sit beside the generated code.

Generator options:
- **`build.rs` in a dedicated `ast-gen`/`ast` crate** (recommended): reads `nodes.spec`, writes `$OUT_DIR/*.rs` (kind enum +
  ranges, payload structs, accessors, visitor trait, arity table `NODE_TYPE_INFO`, `broken_gen`, `clone_relink`,
  `foreach_link`, type-test fns, JSON/debug dump). Pros: ordinary Rust codegen via `quote`/string templates, inspectable output,
  easy to unit test, rust-analyzer sees it. Cons: build.rs runs on every change to the spec only (cargo
  `rerun-if-changed`), which is fine.
- **Proc-macro / `macro_rules!` DSL**: nicer ergonomics (spec lives in Rust source), but 500 nodes expanded in one macro call
  is slow to compile and gives poor error messages; rust-analyzer struggles. Not recommended for the main generator; fine for
  small per-pass helpers.
- Commit the generated output (`src/generated/*.rs`) in addition? Faster CI/no build.rs cost, risk of drift; recommend
  generate-on-build with a CI check that the spec parses and the C++ extractor diff is empty for fidelity audits.

### 3.8 Trade-offs: compile speed, fidelity, memory/perf

- **Compile speed.** One 500-variant enum with large payload structs is the main cost. Mitigations: keep the AST in its own crate
  (changes in passes don't recompile it); generate *non-generic* code (no per-kind monomorphised visitors - visitor methods are
  plain `fn`s with `dyn`-free default bodies, so each pass instantiates only what it overrides); avoid deeply nested
  `match` on `Body` in hot generated paths; put `#[inline]` only on accessors. Visitor trait with 535 default methods
  compiles once per implementing pass; consider a `macro` to generate the 535 chain defaults as a flat table of `fn`
  pointers if trait compile time becomes problematic. Expect the AST crate to be the slowest crate (~tens of seconds
  in release) and the passes to be many small crates.
- **Port fidelity.** Options A mirrors the C++ API names (`replaceWith`, `unlinkFrBack`, `addNext`, `iterateChildren`,
  `cloneTree`, `userNInUse`), so the 80+ V3*.cpp passes can be translated almost line-by-line, and V3Broken ports directly.
  Differences to keep conscious: ids not pointers (no dangling UB), typed upcasts, no virtual calls (kind-switch
  generated functions for `isPure`, `instrCount`, etc., with defaults per group).
- **Memory/perf.** C++ node is >= 160 B + payload with 8-byte pointers. Option A: 40 B header (32-bit ids) + payload; ids
  halve link size; arena indices are dense so SoA user tables and passes over `Vec` are cache-friendly; free-list recycling avoids
  allocator traffic from the many small short-lived nodes V3Const/V3Width create. Pointer chasing cost is unchanged
  (index + base). The generation-stamp scheme gives O(1) user-data clear. Large designs (millions of nodes) stay well
  under C++'s footprint. A single arena enables `Send`-parallel read-only passes (V3Gate/V3Order scalar graphs) via `&Ast`.
- **Risks.** (1) Everything is global-mutable; to keep borrowck out of the way, visitors take `&mut Ast` explicitly - do not
  store `&Ast` across edits. (2) `Id<K>` phantom typing can be circumvented by `NodeId`; keep conversions explicit and
  verify with V3Broken-equivalent between passes in CI. (3) FileLine and V3Number need their own interned/arena types
  (`FileLineId`, `Number` small-buffer 4-state) with no AST back-reference besides error reporting.

### 3.9 Suggested crate split

`carc-number` (V3Number/V3Hash, no deps) - `carc-fileline` - `carc-ast` (spec, build.rs, arena, visitor, broken) -
`carc-ast-ext` (hand-written impls for predicates, dtype helpers, constructors) - one crate per pass family. The front end
(slang bindings -> AST builder) depends on `carc-ast` only.


## 4. Node reachability with a slang front end

Verilator's flow (Verilator.cpp `process()`), in order: V3LinkParse, V3LinkDot (primary), V3LinkResolve, V3LinkLValue,
V3LinkJump, V3LinkInc, V3Param, V3LinkDot (parameterised), V3LinkWith, V3Dead, V3Udp, **V3Width + V3WidthCommit**,
V3LinkLevel (wrapTop), V3Coverage, V3Covergroup, V3RandSequence, V3Randomize, V3Const, V3Undriven, V3Assert*(Pre/Nfa/Assert),
V3Fork, **V3Begin**, V3Tristate, V3LiftExpr, V3Unknown, V3Interface, V3Inst, **V3Scope**, V3LinkDot(linkDotScope), V3Inline,
V3Class, V3Case, V3Task, V3Name, V3Unroll, V3Slice, **V3Active**, V3Decompose, V3BitBlast, V3Life, V3Table, V3Split,
V3TraceDecl, V3Force, Dfg, V3Gate, V3Reorder, **V3Timing**, **V3Delayed**, V3ActiveTop, V3Sampled, **V3Sched** (order/ sched/ triggers),
V3Clock, V3Trace, V3DepthBlock, V3Localize, V3Descope, V3Combine, V3FuncOpt, then C-level lowering **V3Clean, V3Premit, V3Expand**,
V3Subst, V3MergeCond, V3Reloop, V3InlineCFuncs, V3Depth, V3Branch, V3Cast, V3CCtors, V3ExecGraph, V3Common, V3CUse, then emit.

A slang front end performs, in its own elaboration, the work of: preprocessing, parsing, `V3LinkParse/LinkCells/LinkDot`
(name resolution, hierarchical refs, package imports, `Dot`, `ParseRef`, typedef lookup), `V3Param` (parameter/generate
elaboration, including `GenIf/GenFor/GenCase`), most of `V3Width` (type checking, implicit conversions, self-/context-determined
width, assignment-pattern typing, select-kind classification) and part of `V3LinkResolve/LinkJump/LinkInc`. The Carcilator AST
builder should therefore **construct the post-V3Width AST directly** (dtypes assigned, `assertDTypesResolved` true) and
start the ported pipeline around V3Param-done / post-Width. Counts below are from `new AstX` sites in `src/*.cpp|h|y|l`
(the parser grammar `verilog.y` + `V3ParseGrammar` vs everything else); the lists are heuristic by grep and must be
re-checked per node when the builder is written.

### 4.1 Never produced by a slang front end

Method. A raw count shows 199 concrete nodes whose only `new` sites are in the grammar (Appendix B), but "created only by the
parser" is not "never needed": terminal semantic nodes (`Finish`, `FClose`, `CLog2`, the whole `SinD..TanhD` family, struct/enum
dtypes) are created only by the parser because nothing later rewrites them, so the slang builder MUST create them. The 199
were therefore split by whether the node survives to emission: its class (or an ancestor) has a real `emitC()` (not
`V3ERROR_NA`), or `V3EmitC*` has a `visit` for it. Result (heuristic, re-verify per node when the builder is written):

- **(a) Survive to EmitC, builder must produce (52):** `StackTraceF/T`, `SystemF/T`, `TestPlusArgs`, `FGetS`, `FUngetC`, `FEof`, `FGetC`,
  `FClose`, `Finish`, `DumpCtl`, `PrintTimeScale`, `TimeFormat`, `DisableFork`, `URandomRange`, `Dist*` ($dist_*), `Pow`, `NeqWild`,
  `LogEq`, `NeqCase`, `StreamL/R`, `CountBits`, `CLog2`, `RedAnd`, `Atan2D`, `HypotD` and the 22 unary real functions
  (`AcosD`..`TanhD`).
- **(a') Also survive but have no emitC override (type/declaration nodes the parser alone makes):** `StructDType`, `UnionDType`,
  `EnumDType`, `MemberDType`, `ConstDType`, `IfaceGenericDType`(pre-link only), `Iface`, `Port`(see below). Builder must produce
  `StructDType/UnionDType/EnumDType/MemberDType` (and `EnumItem`).
- **(b) No direct emit; consumed or lowered by a link/width/assertion/timing pass (147 minus the (a') items).** Within (b) there are
  two very different sub-classes, and only the first is "never produced":
  - **(b1) Pre-link / pre-width syntax, never produced by a post-width slang builder:**
    `ParseRef`, `Dot`, `UnlinkedRef` (those three have passes' sites), `CastParse`, `ParseHolder`, `WithParse`, `Implicit`, `TypedefFwd`,
    `PackageImport/Export/ExportStarStar`, `DefParam`, `Bind`, `Library`, `Config*`, `GenIf/GenFor/GenCase/GenCaseItem`,
    `BracketArrayDType`, `ParseTypeDType`, `DefImplicitDType`, `WildcardArrayDType`, `BracketRange`, `UnsizedRange`, `WildcardRange`,
    `SelExtract/SelPlus/SelMinus` (-> `Sel`/`ArraySel`/`SliceSel` in V3Width/V3WidthSel), `Pattern`, `PatMember`, `PatternStar/Var`, `TaggedExpr/
    Pattern`, `Matches`, `Inside`/`InsideRange`/`Dist`/`DistItem` (V3Width lowers to compares / randomize constraints), `NewCopy`, `NewDynamic`,
    `PostInc/PostDec/PreInc/PreDec` (V3LinkInc lowers to assignments), `Primitive`, `UdpTable*` (V3Udp lowers UDPs to logic), `StrengthSpec`,
    `NotFoundModule`, `ElabDisplay` (elaboration-time $info/$error), `Empty`, `Unbounded`, `IsUnbounded`.
  - **(b2) Semantic nodes that a post-width builder still produces; consumed by later passes (V3LinkJump, V3Begin, V3Fork, V3Timing,
    V3Task, V3Assert*, V3Randomize, V3Covergroup, V3Coverage):** `Break`, `Continue`, `Return`, `Repeat` (V3LinkJump: if the builder lowers
    these itself they become `JumpBlock/JumpGo/Loop`), `Disable`, `WaitFork`, `Wait`, `Fork`, `Delay`, `EventControl` (V3Timing), `Foreach`
    (see below), `Assert/AssertIntrinsic/Restrict/Cover/AssertCtl` and SVA operators `Implication, SClocked, SConsRep, SGotoRep, SNonConsRep, SAnd,
    SThroughout, SWithin, SEventually, Until, PropAlways, Rising/Falling/Rose/Fell/Stable/Steady, InferredDisable, DefaultDisable,
    DefaultClocking, Clocking*, PropSpec` (V3AssertPre/Nfa/Assert lower to `If`+`Display`/`Stop`, automata, `AlwaysPostponed` etc.),
    covergroup nodes `Cover*, Coverpoint, CoverCross*, CgOptionAssign` (V3Covergroup), constraint/randsequence nodes `Constraint*, RS*, RandSequence`
    (V3Randomize / V3RandSequence), I/O tasks `FOpen/FOpenMcd/FRead/FRewind/FScanF/SScanF/FSeek/FTell/FError/ReadMem/WriteMem`, `TimeD`, `TimeUnit/
    TimePrecision/TimeImport`, `GetInitialRandomSeed`, `ValuePlusArgs`, `IsUnknown`, `CastDynamic`, `BufIf1`, `EqT/NeqT` (these have no
    direct `emitC` and are rewritten in V3Width/V3Task/V3Tristate/V3Unknown/V3Assert; verify the exact lowering when porting), `DpiExport`,
    `SystemCSection`, `ClassExtends`, `Class`-related, `Modport`/`ModportFTaskRef`/`ModportClockingRef`, `Iface` (hierarchy; see below).
- **Special cases found while checking:**
  - `Foreach` is NOT lowered in V3Width: V3Width only visits `AstNodeForeach` to process the header; the lowering to `Loop`
    (`createForeachLoop`) is in V3Begin, so a post-width builder must still produce `Foreach`/`ForeachHeader` (or lower itself).
  - `Cell`/`Pin`/`Module`/`Iface`/`Modport*`/`IntfRef`/`IfaceRefDType` are produced by the builder (post-link: `Cell::modp` set) and consumed by
    V3Inst/V3Interface/V3Inline/V3Scope. They are not "unreachable"; only their pre-link, name-only forms (`UnlinkedRef`, `ClassOrPackageRef`
    pre-link, `Pin::exprp` as unresolved `ParseRef`) are.
  - Parameter-override `Pin`s (`paramsp`) and `GenBlock` (becomes `Begin`) are elaboration artifacts: slang evaluates parameters/generates, so the builder
    emits one `Module` per distinct parameterization (V3Param's job) with plain `Begin` blocks for generate scopes.
  - `Wait`, `WaitFork`, `Disable`, `DisableFork`, `Fork` are consumed by V3Timing/V3Fork (after Width), so a post-width builder produces them.
- **Never newed anywhere** (no `new` site found by grep): `ConsDynArrayItem`, `ConsQueueItem`, `ConsWildcardItem`.

### 4.2 Introduced only by later passes (never by the parser)

158 concrete nodes have no parser `new` site. By producing pass:

| Introduced by | Nodes |
|---|---|
| V3Width (width/type lowering; a slang builder must emit these itself) | `CompareNN`, `ConcatN`, `ReplicateN`, `GetcN`, `GetcRefN`, `PutcN`, `SubstrN`, `ToLowerN/UpperN/StringN`, `AtoN`, `LenN`, `NToI`, `ISToRD`, `RToIRoundS`, `NegateD`, `DivD`, `AddD`, `SubD`, `MulD`, `MulS`, `DivS`, `ModDivS`, `PowSS/SU/US`, `Eq/Neq/Gt/Gte/Lt/Lte` `D/N/S` variants, `CastSize`, `CastWrap`, `SFormatArg`, `ResizeLValue`, `Cvt*` array/packed conversions, `ConsArray/Assoc/DynArray/Queue/Struct/Wildcard`, `AssocSel`, `WildcardSel`, `SliceSel`, `MethodCall`, `StructSel`/`MemberSel` (from `Dot`/member), `ScopeName`, `VoidDType`, `StreamDType`, `AssocArrayDType` |
| V3LinkDot / V3LinkParse (link-time) | `UnlinkedRef`, `EnumItemRef`, `CellRef`, `CellArrayRef`, `ThisRef`, `LambdaArgRef`, `VarXRef`, `ParamTypeDType`, `RequireDType`, `CoverOption`, `InitialAutomaticStmt/StaticStmt`, `With`, `ClassRefDType`, `SysIgnore`, `ConstraintRef` |
| V3Begin / V3LinkJump / V3Fork | `CellInline`, `JumpBlock`, `JumpGo`, `FinishFork`, `RSBreak`, `RSReturn` |
| V3Assert* / V3Covergroup / V3Randomize / V3Force | `PExpr`, `PExprClause`, `CoverpointDType`, `CoverCrossDType`, `SampleQueueDType`, `CDType`, `RandRNG`, `CFuncHard`, `CMethodHard` |
| V3Scope / V3Inline / V3Class / V3Inst | `Scope`, `VarScope`, `TopScope` (via Netlist), `CellInlineScope`, `AliasScope`, `ClassPackage`, `IntfRef`, `CvtUnpackToUnpack` |
| V3Active / V3ActiveTop / V3Delayed / V3Timing / V3Sched / V3Order | `Active`, `AlwaysPre/Post/Postponed/Observed/Reactive`, `NBACommitQueueDType`, `Triggered`, `CAwait`, `ExecGraph`, `CCall/CMethodCall/CNew` |
| V3Coverage / V3Trace / V3TraceDecl / V3ProtectLib | `CoverInc`, `CoverToggle`, `CoverToggleDecl`, `CoverOtherDecl`, `TraceDecl`, `TraceInc`, `TracePushPrefix`, `TracePopPrefix`, `TextBlock`, `CFile`, `VFile` |
| V3Premit / V3Expand / V3Clean / V3Cast / V3Const (C-level lowering) | `ShiftLOvr/ROvr/RSOvr`, `WordSel`, `Extend/ExtendS`, `CCast`, `NullCheck`, `MostSetBitP1`, `MatchMasked`, `CReset`, `CReturn`, `CStmt`, `CExpr`, `CLocalScope`, `CUse`, `AddrOfCFunc`, `Comment` |

(Complete per-node `new`-site file lists are in Appendix A.)

### 4.3 Practical consequences for the Rust port

1. The builder must assign dtypes and emit post-width operator variants itself: it must choose `Add` vs `AddD` vs the string/
   signed variants, insert `Extend/ExtendS` and `Sel` per IEEE 1800 sizing rules (or port V3Width wholesale and generate only pre-width
   forms; the first is faster and slang already computes types, the second maximises bit-exactness with Verilator output).
   **Decision needed up front** - it determines whether `ParseRef/Dot/Sel*`/`Pattern`/`Cast`/... are in the Rust spec.
2. Keep all 496 kinds in the spec anyway (generated code makes this cheap and keeps `typeId` order, visitor chain and
   `V3Hasher`/`brokenGen` identical); mark the pre-link kinds `#[cfg(feature="prewidth")]` if compile time matters.
3. Hierarchy-sensitive passes (V3Inline, V3Scope, V3Param-dependent cell naming) need slang's `InstanceSymbol` mapped onto
   `Module/Cell/Pin` with Verilator's naming (`__PVT__`, `l2Names`, `m_origName`); this is where output-diff risk concentrates.
4. Late kinds (`Scope`, `Active`, `CFunc`, `Trace*`, `Cover*`) are introduced by ported passes, so the builder never has to know
   them - but `V3Broken` post-pass assertions (`assertScoped`, `assertDTypesResolved`) must be toggled at the same points.



## Appendix A. `new AstX` sites outside the parser grammar, for nodes with no parser site (158)

`node: pass files`

- AssocArrayDType: V3AssertPre, V3Width
- CDType: V3Force, V3Randomize
- ClassRefDType: V3AssertPre, V3AstNodes, V3Covergroup, V3Fork, V3LinkDot, V3LinkJump, V3Randomize, V3Width
- ConstraintRefDType: V3AstNodes
- CoverCrossDType: V3Covergroup
- CoverpointDType: V3Covergroup
- EmptyQueueDType: V3AstNodes
- NBACommitQueueDType: V3Delayed
- ParamTypeDType: V3LinkParse
- RequireDType: V3LinkParse
- SampleQueueDType: V3AssertPre
- StreamDType: V3AstNodes
- VoidDType: V3AstNodes, V3LinkDot, V3LinkParse, V3Width
- With: V3LinkDot
- AddrOfCFunc: V3ExecGraph, V3Trace
- CExpr: V3Assert, V3AssertNfa, V3Common, V3Covergroup, V3Descope, V3Force, V3Randomize, V3Sched, V3SenExprBuilder, V3Task, V3Timing, V3TraceDecl, V3Width
- CFuncHard: V3Randomize
- CMethodHard: V3AssertPre, V3Begin, V3Covergroup, V3Delayed, V3DfgPasses, V3Force, V3Randomize, V3Sched, V3SchedTiming, V3SchedTrigger, V3SenExprBuilder, V3Slice, V3Timing, V3Width, V3WidthSel
- CReset: V3CCtors, V3DfgDfgToAst, V3LinkParse, V3LinkResolve, V3Task
- CastSize: V3Width
- CellArrayRef: V3LinkDot
- CellRef: V3LinkDot
- ConstraintRef: V3LinkDot, V3Width
- CvtArrayToArray: V3Const, V3Width
- CvtArrayToPacked: V3Const, V3Width
- CvtPackedToArray: V3Const, V3Premit, V3Width
- CvtUnpackToQueue: V3Width
- CvtUnpackToUnpack: V3Const, V3Inst, V3Simulate, V3Slice, V3Task, V3Width
- EnumItemRef: V3LinkDot
- LambdaArgRef: V3LinkDot, V3LinkWith
- MatchMasked: V3Case, V3DfgDfgToAst
- MemberSel: V3Active, V3AssertPre, V3Covergroup, V3Fork, V3LinkDot, V3Param, V3Randomize
- PExpr: V3AssertPre
- RandRNG: V3Randomize
- SFormatArg: V3Width
- ScopeName: V3Assert, V3LinkResolve, V3Width
- StructSel: V3Const, V3Coverage, V3Covergroup, V3Decompose, V3Randomize, V3Task, V3TraceDecl, V3Width
- SysIgnore: V3LinkDot
- ThisRef: V3LinkDot, V3Randomize
- Triggered: V3OrderCFuncEmitter, V3SchedTiming
- UnlinkedRef: V3LinkDot
- CompareNN: V3Width
- ConcatN: V3SchedTrigger, V3Width
- DivD: V3Width
- DivS: V3Randomize, V3Width
- GetcN: V3Width, V3WidthSel
- GetcRefN: V3WidthSel
- GtD: V3Width
- GtN: V3Width
- GtS: V3Covergroup, V3LinkJump, V3Width
- GteD: V3Covergroup, V3Width
- GteN: V3Width
- GteS: V3Begin, V3Covergroup, V3Randomize, V3Width
- LtD: V3Width
- LtN: V3Width
- LtS: V3Covergroup, V3Randomize, V3Width
- LteD: V3Covergroup, V3Width
- LteN: V3Width
- LteS: V3Begin, V3Covergroup, V3Randomize, V3Width
- ModDivS: V3Width
- PowSS: V3Width
- PowSU: V3Width
- PowUS: V3Width
- ReplicateN: V3Width
- ShiftLOvr: V3Premit
- ShiftROvr: V3Premit
- ShiftRSOvr: V3Premit
- SubD: V3Width
- EqD: V3AstNodes, V3Width
- EqN: V3AstNodes, V3Width
- NeqD: V3AstNodes, V3Width
- NeqN: V3AstNodes, V3Width
- AddD: V3Width
- MulD: V3RandSequence, V3Timing, V3Width
- MulS: V3Randomize, V3Width
- ArraySel: V3AssertNfa, V3AstNodes, V3Begin, V3Case, V3Const, V3Coverage, V3Decompose, V3DfgDfgToAst, V3DfgPasses, V3Force, V3Randomize, V3Sched, V3SchedTrigger, V3Slice, V3Table, V3Task, V3Trace, V3TraceDecl, V3Width, V3WidthSel
- AssocSel: V3AssertPre, V3Randomize, V3Width, V3WidthSel
- WildcardSel: V3WidthSel
- WordSel: V3CCtors, V3Expand
- CCall: V3CCtors, V3DepthBlock, V3Descope, V3ExecGraph, V3OrderCFuncEmitter, V3OrderParallel, V3SchedTiming, V3SchedTrigger, V3SchedUtil, V3Task, V3Trace, V3TraceDecl
- CMethodCall: V3Active, V3Task
- CNew: V3Task
- ConsArray: V3Case, V3Const, V3ExecGraph, V3Randomize, V3Simulate, V3Table, V3Width
- ConsAssoc: V3Width
- ConsDynArray: V3Width
- ConsQueue: V3Width
- ConsStruct: V3Simulate, V3Width
- ConsWildcard: V3Width
- MethodCall: V3Covergroup, V3LinkDot, V3LinkJump, V3Randomize, V3Width
- PutcN: V3Width
- SliceSel: V3WidthSel
- SubstrN: V3Width
- AtoN: V3Width
- CCast: V3Cast, V3Const, V3Expand, V3Force, V3Randomize, V3Subst
- CastWrap: V3Width
- Extend: V3AssertNfa, V3Case, V3Const, V3Covergroup, V3DfgDfgToAst, V3Force, V3Inst, V3Randomize, V3Task, V3Tristate, V3Unroll, V3Width, V3WidthSel
- ExtendS: V3Const, V3Covergroup, V3DfgDfgToAst, V3Inst, V3Premit, V3Randomize, V3Task, V3Width
- ISToRD: V3Task, V3Width
- LenN: V3Begin, V3Width
- MostSetBitP1: V3Unroll
- NToI: V3Width
- NegateD: V3Width
- NullCheck: V3Cast
- RToIRoundS: V3AssertPre, V3Task, V3Timing, V3Width
- ResizeLValue: V3Width
- ToLowerN: V3Width
- ToStringN: V3Width
- ToUpperN: V3Width
- VarXRef: V3AssertPre, V3Inst, V3LinkDot, V3LinkJump, V3Tristate, V3Width
- CAwait: V3SchedUtil, V3Timing
- CLocalScope: V3InlineCFuncs, V3Timing
- CReturn: V3Common, V3Descope, V3Sched, V3SchedTrigger, V3Task
- CStmt: V3Assert, V3AstNodeStmt, V3CCtors, V3Common, V3Covergroup, V3Delayed, V3EmitCFunc, V3ExecGraph, V3Randomize, V3Sched, V3SchedTiming, V3SchedTrigger, V3Task, V3Timing, V3Trace, V3TraceDecl
- Comment: V3ExecGraph, V3InlineCFuncs, V3ProtectLib, V3Task, V3TraceDecl
- CoverInc: V3Coverage, V3FsmDetect
- ExecGraph: V3ExecGraph, V3OrderParallel
- FinishFork: V3LinkJump
- InitialAutomaticStmt: V3LinkParse
- InitialStaticStmt: V3LinkParse
- JumpBlock: V3LinkJump, V3RandSequence
- JumpGo: V3LinkJump, V3RandSequence
- PExprClause: V3AssertPre
- RSBreak: V3LinkJump
- RSReturn: V3LinkJump
- TraceDecl: V3TraceDecl
- TraceInc: V3Trace
- TracePopPrefix: V3TraceDecl
- TracePushPrefix: V3TraceDecl
- Active: V3Active, V3ActiveTop, V3AstNodes, V3Delayed, V3DfgDfgToAst, V3DfgPasses, V3Force, V3FsmDetect, V3Sched, V3SchedTiming, V3Task, V3Timing
- AliasScope: V3Inst
- CFunc: V3AstNodes, V3CCtors, V3Common, V3DepthBlock, V3ExecGraph, V3Order, V3OrderCFuncEmitter, V3Sched, V3SchedTiming, V3SchedUtil, V3Task, V3Trace, V3TraceDecl
- CUse: V3CUse
- CellInline: V3Begin
- CellInlineScope: V3Inline, V3Scope
- CoverOption: V3LinkParse
- CoverToggle: V3Coverage
- IntfRef: V3Interface
- Netlist: V3Global
- Scope: V3Class, V3ExecGraph, V3Scope
- TextBlock: V3ProtectLib
- TopScope: V3AstNodes
- TypeTable: V3AstNodes
- VarScope: V3AstNodes, V3BitBlast, V3ConstPool, V3Decompose, V3Delayed, V3ExecGraph, V3Force, V3SchedTiming, V3SchedTrigger, V3SchedUtil, V3Scope, V3SenExprBuilder, V3SharedTmps, V3Task, V3Timing
- ConsArrayItem: V3AstNodes
- ConsAssocItem: V3Width
- ConsStructItem: V3Simulate, V3Width
- CoverOtherDecl: V3Coverage, V3FsmDetect
- CoverToggleDecl: V3Coverage
- CFile: V3EmitCBase, V3ProtectLib
- VFile: V3ProtectLib
- ClassPackage: V3Class
- AlwaysObserved: V3AssertPre, V3AstNodes
- AlwaysPost: V3Delayed, V3FsmDetect
- AlwaysPostponed: V3Assert, V3AssertPre
- AlwaysPre: V3Delayed
- AlwaysReactive: V3AssertPre
- InitialAutomatic: V3LinkParse
- InitialStatic: V3Assert, V3AssertPre, V3Begin, V3Covergroup, V3DfgPasses, V3FsmDetect, V3LinkParse

## Appendix B. The 199 parser-only concrete nodes, split by survival to emission

"Parser-only" = every `new` site is in the grammar. It does NOT mean the slang builder can skip them; see 4.1.

**(a) real emitC()/EmitC visit - survive to output, builder must produce (52):** StackTraceF, SystemF, TestPlusArgs, FGetS, FUngetC, NeqWild, Pow, URandomRange, LogEq, NeqCase, DistChiSquare, DistExponential, DistPoisson, DistT, StreamL, StreamR, Atan2D, HypotD, CountBits, DistErlang, DistNormal, DistUniform, CLog2, FEof, FGetC, RedAnd, AcosD, AcoshD, AsinD, AsinhD, AtanD, AtanhD, CeilD, CosD, CoshD, ExpD, FloorD, Log10D, LogD, SinD, SinhD, SqrtD, TanD, TanhD, DisableFork, DumpCtl, FClose, Finish, PrintTimeScale, StackTraceT, SystemT, TimeFormat

**(b) no direct emit - consumed/lowered by later passes, or pre-link syntax (147):** BracketArrayDType, ConstDType, DefImplicitDType, EnumDType, IfaceGenericDType, MemberDType, ParseTypeDType, WildcardArrayDType, StructDType, UnionDType, AbortOn, CExprUser, CastParse, Dist, DistItem, EmptyQueue, FError, FOpen, FOpenMcd, FRead, FRewind, FScanF, FSeek, FTell, Falling, Fell, GatePin, GetInitialRandomSeed, Implication, Inside, Matches, NewCopy, NewDynamic, ParseHolder, PatternStar, PatternVar, PropAlways, Rising, Rose, SClocked, SConsRep, SEventually, SGotoRep, SNonConsRep, SScanF, Stable, Steady, TaggedExpr, TaggedPattern, TimePrecision, TimeUnit, Unbounded, Until, ValuePlusArgs, WithParse, BufIf1, CastDynamic, SAnd, SThroughout, SWithin, EqT, NeqT, SelExtract, SelMinus, SelPlus, InferredDisable, TimeD, IsUnbounded, IsUnknown, PostDec, PostInc, PreDec, PreInc, TimeImport, AssertCtl, Break, ConstraintBefore, ConstraintUnique, Continue, Disable, MonitorOff, RSProd, RSProdItem, RSProdList, RSRule, RandSequence, Repeat, Return, Setuphold, WaitFork, Assert, AssertIntrinsic, Restrict, ConstraintForeach, ReadMem, WriteMem, Bind, CgOptionAssign, ClassExtends, Clocking, ClockingItem, Config, ConfigCell, ConfigRule, ConfigUse, Constraint, CoverBinsof, CoverCrossBin, CoverCrossRef, CoverCrossSelect, CoverCrossWith, CoverTransItem, CoverTransSet, CoverWith, DefParam, DefaultClocking, DefaultDisable, DpiExport, ElabDisplay, Empty, GenCaseItem, Implicit, Library, Modport, ModportClockingRef, ModportFTaskRef, PackageExport, PackageExportStarStar, PackageImport, Port, StrengthSpec, SystemCSection, TypedefFwd, UdpTable, UdpTableLine, UdpTableLineVal, CoverCross, Coverpoint, GenCase, GenFor, GenIf, Iface, NotFoundModule, Primitive, BracketRange, UnsizedRange, WildcardRange