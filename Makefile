.PHONY: hub hub-release test ios-core-test ios-state-test tv-test gateway-release

hub:
	./apps/laoda-hub/run.sh

hub-release:
	cargo build --release -p laoda-hub

test:
	cargo test --workspace --locked
	$(MAKE) ios-core-test
	$(MAKE) ios-state-test

ios-core-test:
	swift test --package-path apps/laoda-kuaipao-ios/Core

ios-state-test:
	swift test --package-path apps/laoda-kuaipao-ios

tv-test:
	cd apps/laoda-tv && LAODA_INSTALL_TV=0 ./build.sh :app:testDebugUnitTest :app:lintRelease


gateway-release:
	cargo build --release --locked -p laoda-gateway-server -p laoda-gateway-client

.PHONY: hub-supervisor hub-status hub-update hub-restart hub-rollback
hub-supervisor:
	node "$(CURDIR)/apps/laoda-hub/supervisor/supervisor.mjs" serve-signals

hub-status hub-update hub-restart hub-rollback:
	@node apps/laoda-hub/supervisor/supervisor.mjs $(@:hub-%=%)
