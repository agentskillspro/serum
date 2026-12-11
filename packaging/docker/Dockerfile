# The serum CLI as a container image: ghcr.io/agentskillspro/serum.
#
# Built by the release workflow from the release's static musl binaries, so the
# image runs exactly the binary attached to the GitHub Release (no compile step).
# The build context holds <arch>/serum for each target architecture (amd64, arm64).
#
#   docker run --rm ghcr.io/agentskillspro/serum assess demo --offline
#   docker run --rm -v "$PWD:/work" -e ANTHROPIC_API_KEY ghcr.io/agentskillspro/serum \
#     assess customer-support --cmd ./bot.sh --min-aq 70 --format junit --out serum.xml
#
# Alpine rather than scratch: `--cmd` candidates run through `sh -c`.
FROM alpine:3.21
ARG TARGETARCH
COPY ${TARGETARCH}/serum /usr/local/bin/serum
WORKDIR /work
ENTRYPOINT ["serum"]
CMD ["--help"]
