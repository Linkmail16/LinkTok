#!/bin/bash
set -eo pipefail
OUT="$(mkdir -p "$1" && cd "$1" && pwd)"; W="$OUT/obra"; J="${J:-2}"
[ -f "$OUT/lib/libavcodec.a" ] && [ "$2" != --otra-vez ] && { echo "ya está en $OUT"; exit; }
mkdir -p "$W"; cd "$W"
baja() {
    [ -f "$2" ] || { curl -fsSL --retry 3 -o "$2.part" "$1" && mv "$2.part" "$2"; }
    echo "$3  $2" | sha256sum -c --quiet - || { rm -f "$2"; exit 1; }
    tar xf "$2"
}
if ! command -v nasm >/dev/null; then
    if [ ! -x nasm/bin/nasm ]; then
        baja https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/nasm-2.16.03.tar.xz nasm.tar.xz 1412a1c760bbd05db026b6c0d1657affd6631cd0a63cddb6f73cc6d4aa616148
        (cd nasm-2.16.03 && ./configure --prefix="$W/nasm" && make -j"$J" && make install) >nasm.log 2>&1
    fi
    export PATH="$W/nasm/bin:$PATH"
fi

baja https://github.com/intel/libva/archive/refs/tags/2.14.0.tar.gz libva.tar.gz f21152a2170edda9d1c4dd463d52eaf62b553e83e553c0a946654523cca86d5e
mkdir -p va/include va/lib; cp -r libva-2.14.0/va va/include/
sed 's/@VA_API_MAJOR_VERSION@/1/g; s/@VA_API_MINOR_VERSION@/14/g; s/@VA_API_MICRO_VERSION@/0/g; s/@VA_API_VERSION@/1.14.0/g' \
    va/include/va/va_version.h.in > va/include/va/va_version.h
echo 'int vaInitialize(void *d, int *a, int *b) { return 1; }' | gcc -x c -c - -o va/va.o
ar rcs va/lib/libva.a va/va.o
printf 'Name: libva\nDescription: cabeceras\nVersion: 1.14.0\nCflags: -I%s\nLibs: -L%s -lva\n' "$W/va/include" "$W/va/lib" > va/lib/libva.pc

baja https://ffmpeg.org/releases/ffmpeg-7.1.2.tar.xz ffmpeg.tar.xz 089bc60fb59d6aecc5d994ff530fd0dcb3ee39aa55867849a2bbc4e555f9c304
cd ffmpeg-7.1.2
PKG_CONFIG_PATH="$W/va/lib" ./configure --prefix="$OUT" --enable-static --disable-shared --enable-pic --disable-everything --disable-autodetect \
    --disable-programs --disable-doc --disable-network --disable-debug --disable-avdevice --disable-avfilter --disable-avformat \
    --disable-swscale --disable-swresample --disable-postproc --enable-pthreads --enable-vaapi \
    --enable-decoder=h264,hevc,aac,mp3,opus --enable-parser=h264,hevc --enable-hwaccel=h264_vaapi,hevc_vaapi \
    --extra-cflags="-ffunction-sections -fdata-sections" >"$W/configure.log" || { tail -20 ffbuild/config.log; exit 1; }
make -j"$J" >"$W/make.log" 2>&1 || { tail -30 "$W/make.log"; exit 1; }
make install-libs install-headers >>"$W/make.log" 2>&1
du -ch "$OUT"/lib/*.a | tail -4
