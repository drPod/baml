// BEP-020: Optional chaining (?.) and null coalescing (??)
// Tests parsing, AST lowering, and type inference for the new operators.
// NOTE: VIR/MIR codegen not yet supported for these operators (pending port).

class Address {
    street string
    zip string?
}

class User {
    name string
    address Address?
}

// Functions using optional chaining and null coalescing.
// These test that the parser correctly handles the new syntax and
// that TIR type inference produces correct types.

// Optional field access: obj?.field
function OptionalFieldAccess(user: User?) -> string? {
    user?.name
}

// Null coalescing: expr ?? default
function NullCoalesceBasic(x: int?, y: int) -> int {
    x ?? y
}

// Optional chaining with null coalescing
function OptionalChainWithDefault(user: User?, fallback: string) -> string {
    user?.name ?? fallback
}

// Chained optional access: obj?.field1?.field2
function ChainedOptionalAccess(user: User?) -> string? {
    user?.address?.street
}

// Nested optional chaining on nullable field
function NestedOptionalChain(user: User?) -> string? {
    user?.address?.zip
}
