.PHONY: parser build clean test help install dist version-patch version-minor version-major

# Default target
all: clean build install

# Install dependencies and setup virtual environment
install:
	@echo "Setting up Python virtual environment..."
	@if [ ! -d "venv" ]; then \
		python3.12 -m venv venv || python3 -m venv venv; \
		echo "✓ Virtual environment created"; \
	else \
		echo "✓ Virtual environment already exists"; \
	fi
	@echo "Installing fiducia and dependencies..."
	@. venv/bin/activate && pip install -e .
	@echo "✓ Fiducia installed in development mode"
	@echo ""
	@echo "To activate the virtual environment, run:"
	@echo "  source venv/bin/activate"
	@echo ""
	@echo "Then you can use the 'fiducia' command directly:"
	@echo "  fiducia parse data-diode.fi"
	@echo "  fiducia validate data-diode.fi"
	@echo "  fiducia compile data-diode.fi"
	@echo "  fiducia fi2xml data-diode.fi"

# Generate parser from grammar
parser:
	@echo "Generating parser from Fiducia.g4..."
	@mkdir -p src/parser
	antlr4 -Dlanguage=Python3 Fiducia.g4 -o src/parser
	@echo "✓ Parser generated successfully in src/parser/ directory"

# Build parser and distributable wheel
build: parser dist

# Parse a file (usage: make parse data-diode.fi)
parse:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && fiducia parse $(filter-out $@,$(MAKECMDGOALS)); \
	else \
		python3 src/fiducia.py parse $(filter-out $@,$(MAKECMDGOALS)); \
	fi

# Validate a file (usage: make validate data-diode.fi)
validate:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && fiducia validate $(filter-out $@,$(MAKECMDGOALS)); \
	else \
		python3 src/fiducia.py validate $(filter-out $@,$(MAKECMDGOALS)); \
	fi

# Compile a file (usage: make compile data-diode.fi)
compile:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && fiducia compile $(filter-out $@,$(MAKECMDGOALS)); \
	else \
		python3 src/fiducia.py compile $(filter-out $@,$(MAKECMDGOALS)); \
	fi

# Convert Fiducia to SDF XML (usage: make fi2xml data-diode.fi)
fi2xml:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && fiducia fi2xml $(filter-out $@,$(MAKECMDGOALS)); \
	else \
		python3 src/fiducia.py fi2xml $(filter-out $@,$(MAKECMDGOALS)); \
	fi

# Catch-all target to prevent "No rule to make target" errors for filenames
%:
	@:

# Run tests
test:
	@python3 tests/run_tests.py

# Build distributable wheel
dist:
	@echo "Building wheel distribution..."
	@if [ -d "venv" ]; then \
		. venv/bin/activate && pip install --upgrade build && python -m build; \
	else \
		echo "Error: Virtual environment not found. Run 'make install' first."; \
		exit 1; \
	fi
	@echo "✓ Wheel built in dist/ directory"
	@ls -lh dist/

# Clean generated files (keeps venv/)
clean:
	@echo "Cleaning generated files..."
	@rm -rf src/parser/
	@rm -rf dist/
	@rm -rf src/*.egg-info/
	@find . -type d -name "__pycache__" -exec rm -rf {} + 2>/dev/null || true
	@find . -type f -name "*.pyc" -exec rm -f {} + 2>/dev/null || true
	@echo "✓ Build artifacts removed (venv/ preserved)"

# Version bumping (manual)
version-patch:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && pip install bump2version && bump2version patch; \
	else \
		pip install bump2version && bump2version patch; \
	fi

version-minor:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && pip install bump2version && bump2version minor; \
	else \
		pip install bump2version && bump2version minor; \
	fi

version-major:
	@if [ -d "venv" ]; then \
		. venv/bin/activate && pip install bump2version && bump2version major; \
	else \
		pip install bump2version && bump2version major; \
	fi

# Show help
help:
	@echo "Fiducia Language Makefile"
	@echo ""
	@echo "Setup:"
	@echo "  make install          - Create venv and install dependencies"
	@echo ""
	@echo "Targets:"
	@echo "  make parser           - Generate parser from Fiducia.g4"
	@echo "  make build            - Build parser and distributable wheel"
	@echo "  make parse <file>     - Parse a Fiducia file"
	@echo "  make validate <file>  - Run semantic validation"
	@echo "  make compile <file>   - Parse and validate a file"
	@echo "  make test             - Run validation tests"
	@echo "  make dist             - Build distributable wheel"
	@echo "  make clean            - Remove build artifacts (preserves venv/)"
	@echo "  make version-patch    - Bump patch version (0.1.0 -> 0.1.1)"
	@echo "  make version-minor    - Bump minor version (0.1.0 -> 0.2.0)"
	@echo "  make version-major    - Bump major version (0.1.0 -> 1.0.0)"
	@echo "  make help             - Show this help message"
	@echo ""
	@echo "Examples:"
	@echo "  make install"
	@echo "  source venv/bin/activate"
	@echo "  make parser"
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
