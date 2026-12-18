# Compatibility for existing make users. Windows can run node make.mjs directly.
targets := hub hub-release test rust-test ios-core-test ios-state-test tv-test gateway-release \
           hub-supervisor hub-status hub-update hub-restart hub-rollback help
.PHONY: $(targets)
$(targets):
	@node make.mjs $@
