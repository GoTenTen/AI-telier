# Luau (Roblox) traps

This project is Luau, not plain Lua and not JavaScript or Python.

- Tables and arrays start at index 1, never 0. `{ {1000, "K"} }[1][1]`
  is 1000; `[0]` is nil. Loop with `for i, item in list do` or
  `for i = 1, #list do`.
- Start every module with `--!strict` like the others, and end it with
  `return` of the module table.
- Load shared modules the way the existing files do, for example
  `local ReplicatedStorage = game:GetService("ReplicatedStorage")` then
  `require(ReplicatedStorage.Shared.Name)`. The headless test runner only
  finds modules loaded that way: never `require("Name")` or
  `require(script.Parent.Name)` unless the files around you do it.
- A test suite is a module with `run()` returning `(passed, failed)` and
  printing a last line `Name: X passed, Y failed`. Copy an existing
  `*Tests.luau` file.
- `math.floor(x * 10)` on a float can land just below a whole number
  (`7.1 * 10` is 70.999...). To truncate a decimal safely, work in whole
  numbers first (`value // 100` for tenths of a thousand) or add a tiny
  epsilon before flooring.
- Keep type annotations simple, or leave them out on local tables.
  `{ number, string }` is NOT a tuple type in Luau; a list of pairs is
  just `local UNITS = { { 1e12, "T" }, { 1e9, "B" } }` with no annotation.
- `x // y` is floor division, `x % y` the remainder; `string.format("%d", n)`
  needs a whole number.
- Errors show the line of the bundled test file, not of your file: read
  your own file to find it.
