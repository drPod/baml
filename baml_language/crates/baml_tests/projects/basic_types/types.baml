class User {
    id int
    name string
    email string
}

enum Status {
    Active
    Inactive
}

// String literal type tests
type Role = "user" | "assistant" | "system"

// Optional string literal - regression test for from_type_text
type OptionalRole = "admin"?

// Array of string literal
type RoleList = "reader"[]

// Optional array of string literal
type OptionalRoleList = "writer"[]?

// Optional int literal
type OptionalCode = 200?

// Optional bool literal
type OptionalFlag = true?

// Array of union - tests parenthesized union in array
type MixedList = (int | string)[]

// Map with union value type
type MixedMap = map<string, int | string>

// Union of arrays (different from array of union)
type UnionOfArrays = int[] | string[]

// Nested array of parenthesized union: should be List<List<Union(int, bool)>>
type NestedUnionArray = (int | bool)[][]

// Optional in array: should be List<Optional<string>>
type OptionalInArray = string?[]

// Optional array of optional: string?[]? = Optional<List<Optional<string>>>
type OptionalArrayOfOptional = string?[]?

// Double-nested array of primitives: List<List<int>>
type NestedIntArray = int[][]

// Triple-nested array: List<List<List<int>>>
type TripleNestedArray = int[][][]

// Parenthesized union in nested array with optional: (int | bool)[][]?
type NestedUnionArrayOpt = (int | bool)[][]?

// Optional parenthesized union in array: (int | bool)?[]
type OptUnionInArray = (int | bool)?[]

// A really long type that should wrap to multiple lines
type ReallyLongMapType = map<string, "fieopwaiwjepfoiwajpoweijf" | int | string | bool | float | int[] | string[] | map<string, int | string> | map<string, map<string, int | string>> | map<string, map<string, map<string, int | string>>> | map<string, map<string, map<string, map<string, int | string>>>>>