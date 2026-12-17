FROM gcr.io/oss-fuzz-base/base-builder-rust:v1
# Ubuntu mirrors briefly serve inconsistent indexes while they sync ("File
# has unexpected size"); retry with a fresh index list instead of failing
# the whole fuzzing job.
RUN for attempt in 1 2 3 4 5; do \
        apt-get -o Acquire::Retries=3 update \
            && apt-get -o Acquire::Retries=3 install -y --no-install-recommends zip \
            && break; \
        [ "$attempt" -eq 5 ] && exit 1; \
        rm -rf /var/lib/apt/lists/*; \
        sleep $((attempt * 30)); \
    done
COPY . $SRC/mzstd
WORKDIR $SRC/mzstd
COPY .clusterfuzzlite/build.sh $SRC/
