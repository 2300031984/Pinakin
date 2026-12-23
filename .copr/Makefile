# COPR's "make srpm" method (D108). COPR runs this as root, in a mock
# chroot of the latest Fedora with network, from the top of a clone:
#
#   make -f .copr/Makefile srpm outdir=OUTDIR spec=SPEC
#
# SPEC is ignored: the spec is always packaging/rpm/pinakin.spec. The
# source rpm carries the crates, so the builds need no network.
top := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/..)

srpm:
	dnf -y install git-core cargo rpm-build tar gzip xz
	$(top)/packaging/rpm/make-srpm.sh "$(outdir)"

.PHONY: srpm
