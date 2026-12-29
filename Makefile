CMDS= run create instances images ports show modify console sh cp start stop \
		restart rename clone delete prune completions

build:
	cargo build

clean:
	cargo clean

format:
	cargo fmt --check

fix-format:
	cargo fmt

lint:
	cargo clippy --all-targets -- -D warnings

fix-lint:
	cargo clippy --all-targets --fix --allow-dirty --allow-staged

yamllint:
	yamllint --strict .

shellcheck:
	shellcheck .github/scripts/*.sh scripts/*.sh

test:
	cargo test

test-system:
	cargo test --test system -- --ignored --nocapture

audit:
	cargo audit

update:
	cargo update

check: format lint yamllint shellcheck test audit

fix: fix-format fix-lint

generate-image-list:
	cargo run --bin cubic-generate-image-list -- src/image/images.toml

doc:
	@./scripts/generate-page.sh v0.0.0-dev
	@python3 -m http.server -d target/page 4000

vulnlog:
	vulnlog validate --strict vulnlog.yml
	vulnlog fmt --check vulnlog.yml

fix-vulnlog:
	vulnlog fmt vulnlog.yml

suppress:
	@vulnlog suppress vulnlog.yml -o .cargo/audit.toml

release:
	sed "s/^\(version =\).*$$/\1 \"${version}\"/g" -i Cargo.toml
	make build
