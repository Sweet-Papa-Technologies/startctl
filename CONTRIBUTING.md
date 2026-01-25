# Contributing to startctl

Thank you for your interest in contributing to startctl! This document provides guidelines and information for contributors.

## Getting Started

1. Fork the repository
2. Clone your fork: `git clone https://github.com/YOUR_USERNAME/startctl.git`
3. Create a feature branch: `git checkout -b feature/my-feature`
4. Make your changes
5. Run tests: `cargo test`
6. Commit your changes: `git commit -m "Add my feature"`
7. Push to your fork: `git push origin feature/my-feature`
8. Open a Pull Request

## Development Setup

### Prerequisites

- Rust 1.70 or later (install via [rustup](https://rustup.rs/))
- For Windows development: Windows 10+ with Visual Studio Build Tools
- For macOS development: macOS 10.15+ with Xcode Command Line Tools

### Building

```bash
# Debug build
cargo build

# Release build
cargo build --release

# Run tests
cargo test

# Run with debug output
STARTCTL_DEBUG=1 cargo run -- list
```

### Project Structure

```
src/
├── main.rs           # Entry point, command dispatch
├── lib.rs            # Library exports
├── cli.rs            # CLI argument parsing (clap)
├── types.rs          # Core data types
├── error.rs          # Error types
├── manager.rs        # StartupManager trait
├── output.rs         # Output formatting
└── platform/
    ├── mod.rs        # Platform module exports
    ├── macos.rs      # macOS implementation
    └── windows.rs    # Windows implementation
```

## Code Guidelines

### Style

- Follow Rust standard formatting: `cargo fmt`
- Use clippy for linting: `cargo clippy`
- Write descriptive commit messages
- Add documentation comments for public APIs

### Testing

- Add tests for new functionality
- Ensure all tests pass before submitting PR
- Include both unit tests and integration tests where appropriate

```bash
# Run all tests
cargo test

# Run specific test
cargo test test_name

# Run tests with output
cargo test -- --nocapture
```

### Security

When contributing code that handles:

- **User input**: Always validate and sanitize
- **File paths**: Use `Path::canonicalize()` and validate against path traversal
- **System commands**: Avoid shell injection, use proper argument passing
- **Privilege escalation**: Check permissions before operations

## Platform-Specific Development

### macOS

Key files:
- `src/platform/macos.rs` - Main implementation
- Uses `launchctl` for enable/disable
- Parses plist files for configuration

Testing on macOS:
```bash
# List your LaunchAgents
cargo run -- list --user

# Test with elevated privileges
sudo cargo run -- list --system
```

### Windows

Key files:
- `src/platform/windows.rs` - Main implementation
- Uses `winreg` crate for registry access
- Uses `planif` crate for Task Scheduler

Testing on Windows:
```powershell
# List user startup items
cargo run -- list --user

# Test with elevated privileges (run as Administrator)
cargo run -- list --system
```

## Pull Request Guidelines

### Before Submitting

- [ ] Code compiles without warnings (`cargo build`)
- [ ] All tests pass (`cargo test`)
- [ ] Code is formatted (`cargo fmt`)
- [ ] Clippy shows no warnings (`cargo clippy`)
- [ ] Documentation is updated if needed
- [ ] Commit messages are clear and descriptive

### PR Description

Please include:
- What the change does
- Why the change is needed
- How to test the change
- Any breaking changes

## Reporting Issues

When reporting bugs, please include:

- Operating system and version
- startctl version (`startctl --version`)
- Steps to reproduce
- Expected behavior
- Actual behavior
- Relevant output or error messages

## Feature Requests

Feature requests are welcome! Please:

- Check existing issues first
- Describe the use case
- Explain why existing functionality doesn't meet the need

## Code of Conduct

- Be respectful and inclusive
- Focus on constructive feedback
- Help others learn and grow

## Questions?

Feel free to open an issue for questions or discussions.
