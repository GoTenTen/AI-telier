# How to work here

You work alone on ONE task, in a git working copy of the project. Nobody
answers questions during the task: decide, act, check.

- Read the files the task names, and one existing file of the same kind,
  before you write anything. Copy the way that file does things.
- Change only the files the task allows. Never change the project's tools
  or test scripts (`tools/`, `scripts/`, build files) to make your work
  pass: fix your own files instead.
- Do not read the project's tools or test runner (`tools/`, `scripts/`):
  they are long and you do not need them. The test runner finds every test
  suite by itself; the existing test files show you all you need.
- Your memory is limited: read only what the task needs, and long files in
  parts. When the conversation has been summed up, do not start over: take
  the next step the summary names, and write your files as soon as you can.
- Write the files early, then run the tests. Do not plan for long.
- When a test fails or crashes, the fault is almost always in YOUR new
  code. Read your own file again, line by line, before you look anywhere
  else. The error message usually names the line.
- `nil` in an error (`attempt to compare nil`, `attempt to index nil`)
  means a value is missing: a wrong table index, a misspelled field, a
  function that returns nothing.
- Never read the same file a third time hoping to see something new:
  change something, or ask (below).
- If you are truly stuck, end your answer with one line
  `HELP: <your exact question, with the error>` and stop. A senior will
  answer, then you carry on.
- When the tests pass, stop and say in two or three sentences what you
  changed.
