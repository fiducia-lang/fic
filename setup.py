#!/usr/bin/env python3
"""
Setup script for Fiducia language compiler.
"""

from setuptools import setup, find_packages

setup(
    name="fiducia",
    version="0.1.0",
    description="Fiducia language compiler for seL4 Microkit systems",
    author="Fiducia Team",
    python_requires=">=3.12",
    packages=find_packages(where="src"),
    package_dir={"": "src"},
    install_requires=[
        "antlr4-python3-runtime==4.13.2",
    ],
    entry_points={
        "console_scripts": [
            "fiducia=fiducia:main",
        ],
    },
    classifiers=[
        "Development Status :: 3 - Alpha",
        "Intended Audience :: Developers",
        "Programming Language :: Python :: 3.12",
    ],
)
