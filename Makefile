SHELL := /bin/bash
pg_port ?= 5499
mysql_port ?= 3317
oracle_port ?= 1521
postgres_url ?= postgres://root:password@localhost:$(pg_port)/rainfrog?sslmode=disable
mysql_url ?= mysql://root:password@localhost:$(mysql_port)/rainfrog?useSSL=false
sqlite_url ?= sqlite://./dev/rainfrog.sqlite3
oracle_url ?= jdbc:oracle:thin:rainfrog/password@localhost:$(oracle_port):rainfrog
duckdb_url ?= ./dev/rainfrog.db
url ?= $(postgres_url)
version ?= ""

.DEFAULT_GOAL := restart

.PHONY: dev profile restart release fork-release ci ci-signoff upstream-status
dev:
	cargo run -- -u $(url)

dev-postgres:
	cargo run -- -u $(postgres_url)

dev-mysql:
	cargo run -- -u $(mysql_url)

dev-sqlite:
	cargo run -- -u $(sqlite_url)

dev-oracle:
	cargo run -- -u $(oracle_url)

dev-duckdb:
	cargo run -- -u $(duckdb_url) --driver duckdb

dev-termux:
	cargo run --no-default-features -- -u $(url)

dev-termux-sqlite:
	cargo run --no-default-features -- -u $(sqlite_url)

profile:
	cargo flamegraph --post-process flamelens --root -- -u $(url)

db-up: duckdb-up ci-db-up

duckdb-up:
	duckdb ./dev/rainfrog.db < ./dev/duckdb_init.sql

ci-db-up:
	sqlite3 ./dev/rainfrog.sqlite3 < ./dev/sqlite_init.sql
	PG_PORT=$(pg_port) MYSQL_PORT=$(mysql_port) ORACLE_PORT=$(oracle_port) docker compose up -d --wait
	sleep 1

db-down:
	rm -f ./dev/rainfrog.sqlite3
	rm -f ./dev/rainfrog.db
	docker compose kill
	docker compose rm -f -v

restart: db-down db-up dev

release:
	@if echo "$$(git remote get-url origin)" | grep -q drydevelopment; then \
		echo "make release is the upstream crates.io/Docker flow."; \
		echo "on this fork use: make fork-release version=0.4.7-dry.N"; \
		echo "see docs/fork-releases.md"; \
		exit 1; \
	fi
	@if [ -z "$(version)" ]; then echo "version is required"; exit 1; fi
	git checkout main
	git pull
	@if [ $$(git tag -l "v$(version)") ]; then echo "version already exists"; exit 1; fi
	git checkout -b release/v$(version) && git push -u origin release/v$(version)
	sed -i "" "s/^version = .*/version = \"$(version)\"/" ./Cargo.toml
	cargo build
	git status
	git add Cargo.toml
	git add Cargo.lock
	git commit -m "bump to v$(version)"
	git push
	gh pr create --fill --label no-release-notes
	gh pr diff | cat
	@read -n 1 -p "are you sure you want to release v$(version)? [Y/n] " confirmation && if [ "$$confirmation" = "Y" ]; then echo " continuing..."; else echo " aborting..."; exit 1; fi
	gh pr merge --admin --squash
	git checkout main
	git pull
	git tag "v$(version)" main
	git push origin "v$(version)"

ci:
	cargo fmt --all --check
	cargo clippy --all-targets --all-features --workspace -- -D warnings
	cargo test --workspace --all-features

upstream-status:
	git fetch origin
	git fetch upstream
	@echo "origin/main:   $$(git log -1 --oneline origin/main)"
	@echo "upstream/main: $$(git log -1 --oneline upstream/main)"
	@echo "merge-base:    $$(git log -1 --oneline $$(git merge-base origin/main upstream/main))"
	@set -- $$(git rev-list --left-right --count origin/main...upstream/main); \
	echo "origin ahead / behind: $$1 / $$2"; \
	if [ "$$2" = 0 ]; then \
	  echo "origin/main already contains upstream/main"; \
	else \
	  echo "merge needed. keep-ours on conflict:"; \
	  echo "  .github/workflows/ci.yml"; \
	  echo "  .github/workflows/cd.yml"; \
	  echo "  Makefile"; \
	  echo "  Cargo.toml"; \
	  echo "  CHANGELOG.md"; \
	  echo "  AGENTS.md"; \
	  echo "  .config/rainfrog_config.toml"; \
	fi

ci-signoff: ci
	@echo "$$(git remote get-url origin)" | grep -q 'drydevelopment/rainfrog' || { echo "origin is not drydevelopment/rainfrog"; exit 1; }
	gh api repos/drydevelopment/rainfrog/statuses/$$(git rev-parse HEAD) \
	  --method POST \
	  -f state=success \
	  -f context=local-ci \
	  -f description='fmt + clippy -D warnings + cargo test --workspace --all-features'

fork-release:
	@if [ -z "$(version)" ]; then echo "version is required, e.g. make fork-release version=0.4.7-dry.1"; exit 1; fi
	@case "$(version)" in *-dry.*) ;; *) echo "fork versions must look like 0.4.7-dry.1"; exit 1 ;; esac
	@echo "$$(git remote get-url origin)" | grep -q 'drydevelopment/rainfrog' || { echo "origin is not drydevelopment/rainfrog"; exit 1; }
	@git diff --quiet && git diff --cached --quiet || { echo "working tree is dirty"; exit 1; }
	@test "$$(git branch --show-current)" = "main" || { echo "check out main first"; exit 1; }
	git pull origin main
	@grep -q "^## \[$(version)\]" CHANGELOG.md || { echo "CHANGELOG.md has no ## [$(version)] section"; exit 1; }
	@if [ $$(git tag -l "v$(version)") ]; then echo "tag v$(version) already exists"; exit 1; fi
	sed -i "" "s/^version = .*/version = \"$(version)\"/" ./Cargo.toml
	cargo build
	git add Cargo.toml Cargo.lock
	git commit -m "bump to v$(version)"
	git tag "v$(version)"
	git push origin main
	git push origin "v$(version)"
	gh release create "v$(version)" --repo drydevelopment/rainfrog --title "v$(version)" --generate-notes
