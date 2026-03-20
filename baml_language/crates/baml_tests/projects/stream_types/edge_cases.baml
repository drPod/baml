class SelfRef {
  name string
  children SelfRef[]
}

class AllMustExist {
  a int @stream.must_exist
  b string @stream.must_exist
  c float @stream.must_exist
}

class AllDone {
  a int @stream.done
  b string @stream.done
  c EdgeFoo @stream.done
}

class EdgeFoo {
  x int
}

class NeverFields {
  lit_int 42
  lit_str "fixed"
  lit_bool true
}

// GAP 5: @@stream.must_exist on a class makes pending_default return Never.
// In a union where all variants are pending=Never, the union itself gets
// @sap.pending_never instead of prepending null.
//
// Without the fix: pending_default(MustExistClass) = Null, so the union
// gets PrependNull → `null | MustExistClass$stream | 5 @sap.parse_without_null`.
// With the fix: pending_default(MustExistClass) = Never (due to @@stream.must_exist),
// literal 5 is also Never, so union gets InherentlyNever → `@sap.pending_never`.
class MustExistClass {
  v int
  @@stream.must_exist
}

class UnionWithMustExist {
  // Both variants are pending=Never: MustExistClass via @@stream.must_exist,
  // literal 5 inherently. Union should get @sap.pending_never, not null prepended.
  mixed MustExistClass | 5
}
