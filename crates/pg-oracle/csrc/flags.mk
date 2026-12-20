# Prints the tools and flags PostgreSQL's own build used, one NAME=value per
# line, so build.rs compiles the oracle's C files exactly as PostgreSQL
# compiled its own (-O2 -fwrapv -fno-strict-aliasing, include paths, ...).
#
#   make -s --no-print-directory -f flags.mk top_builddir=<built tree> pgo-flags
include $(top_builddir)/src/Makefile.global

.PHONY: pgo-flags
pgo-flags:
	@echo 'CC=$(CC)'
	@echo 'CFLAGS=$(CFLAGS)'
	@echo 'CPPFLAGS=$(CPPFLAGS)'
	@echo 'BISON=$(BISON)'
	@echo 'BISONFLAGS=$(BISONFLAGS)'
	@echo 'AR=$(AR)'
	@echo 'LIBS=$(LIBS)'
