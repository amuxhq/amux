# The machine every sandbox starts as, as an image: on Fly Sprites, on E2B
# and on a person's own computer. install.sh says what is on it.
#
# Built and checked by sandbox/build.sh.

FROM ubuntu:24.04 AS machine

COPY install.sh /tmp/install.sh
# The kernel is for a person's own computer, which boots this image as a
# machine; Sprites and E2B have their own. A machine's id is made as it first
# starts.
RUN KERNEL=linux-image-virtual bash /tmp/install.sh \
 && rm -f /tmp/install.sh /etc/machine-id /var/lib/dbus/machine-id && touch /etc/machine-id

# One layer, so that what an earlier step deleted isn't downloaded.
FROM scratch
COPY --from=machine / /
ENV LANG=en_US.UTF-8 PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
LABEL org.opencontainers.image.source=https://github.com/amuxhq/amux
CMD ["/bin/bash"]
