ROOT := $(abspath ..)
VERSION := $(shell cat $(ROOT)/VERSION)
BUILD := $(ROOT)/build
PY ?= python3

.PHONY: all clean stage stage-driver stage-companion aur-src

all: stage

clean:
	rm -rf $(BUILD)

stage:
	$(PY) $(ROOT)/packaging/stage.py all --force-build

stage-driver:
	$(PY) $(ROOT)/packaging/stage.py driver --force-build

stage-companion:
	$(PY) $(ROOT)/packaging/stage.py companion --force-build

# Produce staged tarballs PKGBUILDs can inspect locally.
aur-src: stage
	mkdir -p $(BUILD)/aur
	tar -C $(BUILD)/stage-driver -czf $(BUILD)/aur/flydigi-vader4d-$(VERSION).tar.gz .
	tar -C $(BUILD)/stage-companion -czf $(BUILD)/aur/flydigi-spacestation-$(VERSION).tar.gz .
	@echo "AUR-style staged tarballs in $(BUILD)/aur/"
