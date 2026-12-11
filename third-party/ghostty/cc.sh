#!/bin/sh
# What build.sh puts on the PATH as `cc` for the MSVC targets. Zig asks the
# host's C compiler where libc lives before it builds for MSVC: the include
# directory (`cc -E -Wp,-v`, checked for stdlib.h) and the C runtime's
# directory (`cc -print-file-name=...`). Nothing built for those targets
# includes a C header or links a C runtime, so empty stand-ins answer, and a
# Linux worker needs no C compiler. AMUX_STUB_LIBC is their directory.
for arg; do
  case "$arg" in
    -print-file-name=*) echo "$AMUX_STUB_LIBC/lib/${arg#-print-file-name=}"; exit 0 ;;
  esac
done
printf '#include <...> search starts here:\n %s\nEnd of search list.\n' "$AMUX_STUB_LIBC/include" >&2
