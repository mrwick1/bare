# A constructor is compiled before its fields run

www.airindia.com stopped the engine at each open, in v0.1.51 and later: `interp.rs`, "a context".

The fields of a base class run in a frame on top of the frame of the constructor. At the first `new`, the constructor is still a stub, so its frame has the size of the stub. A field that makes an object of the same class compiles the constructor while that frame waits. At the return from the fields, the loop takes the size of the frame from the new code. The frame pointer is then wrong, and the constructor reads its record from the wrong place. Angular does this in `MatDialog`: a field asks the injector for the parent dialog, which is an object of the same class.

Now the construct call compiles a stub before it pushes the frame of the fields. A nested construct (`Reflect.construct`) runs the fields in another machine and had no error.

Another design is to keep the frame size in the record. It costs a store at each call, for a case that happens once in the life of a class.

## Checks

- `interp_fields_stub_tests.rs`: a base class, a derived class, a field that throws, and `Reflect.construct`. Both tests stopped the engine before the change.
- www.airindia.com opens in 3 of 3 runs and shows its home page.
