.PHONY: build clean test help

# Default target
all: build

# Generate parser from grammar
build:
	@echo "Generating parser from Fiducia.g4..."
	antlr4 -Dlanguage=Python3 Fiducia.g4 -o build
	@echo "✓ Parser generated successfully in build/ directory"

# Parse a file (usage: make parse data-diode.fi)
parse:
	@python3 src/fiducia.py parse $(filter-out $@,$(MAKECMDGOALS))

# Validate a file (usage: make validate data-diode.fi)
validate:
	@python3 src/fiducia.py validate $(filter-out $@,$(MAKECMDGOALS))

# Compile a file (usage: make compile data-diode.fi)
compile:
	@python3 src/fiducia.py compile $(filter-out $@,$(MAKECMDGOALS))

# Catch-all target to prevent "No rule to make target" errors for filenames
%:
	@:

# Run tests
test:
	@python3 tests/run_tests.py

# Clean generated files
clean:
	@echo "Cleaning build directory..."
	rm -rf build/
	@echo "✓ Build directory removed"

# Show help
help:
	@echo "Fiducia Language Makefile"
	@echo ""
	@echo "Targets:"
	@echo "  make build            - Generate parser from Fiducia.g4"
	@echo "  make parse <file>     - Parse a Fiducia file"
	@echo "  make validate <file>  - Run semantic validation"
	@echo "  make compile <file>   - Parse and validate a file"
	@echo "  make test             - Run validation tests"
	@echo "  make clean            - Remove generated parser files"
	@echo "  make help             - Show this help message"
	@echo ""
	@echo "Examples:"
	@echo "  make build"
	@echo "  make parse data-diode.fi"
	@echo "  make validate data-diode.fi"
	@echo "  make compile data-diode.fi"
	@echo ""
	@echo "Advanced Features:"
	@echo "  For advanced parsing options (e.g., -tree, -gui), use Python directly:"
	@echo "  python3 src/fiducia.py parse data-diode.fi -tree"
	@echo "  Or use antlr4 commands:"
	@echo "  antlr4-parse Fiducia.g4 program data-diode.fi -tree"
	@echo "  antlr4-parse Fiducia.g4 program data-diode.fi -gui"
