# Lunet screenshot OCR

This folder contains a small local Tesseract worker and the fast English and
Ukrainian LSTM models. The shell starts the worker on request and sends it
greyscale pixels and model bytes over an anonymous pipe. The worker has no
file names, model download step, telemetry or microphone access. These are
independent of the optional speech model.

## Sources and licenses

* [Tesseract 5.5.6](https://github.com/tesseract-ocr/tesseract/tree/5.5.6)
  under Apache 2.0. See LICENSE-tesseract.
* [Leptonica 1.87.0](https://github.com/DanBloomberg/leptonica/tree/1.87.0)
  under its BSD-style license. See LICENSE-leptonica.
* [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast/tree/87416418657359cb625c412a48b6e1d6d41c29bd),
  languages eng and ukr. See LICENSE-tessdata.

## Build on x64 Windows

Use a clean directory in an x64 Visual Studio developer PowerShell session with
MSVC, CMake, Ninja and Python on PATH. Extract the tagged sources into
leptonica-1.87.0 and tesseract-5.5.6. Copy ocr.cpp here. Fetch the two
.traineddata files from the pinned tessdata_fast tree above. Check SHA-256
before compiling.

```text
fa2b40c5caea96d1bb93a97486262aed8731b69ce25a84a6bf5d25323e33f631  leptonica-1.87.0.tar.gz
0344a7f4dee60cb59aa3898537db71e704657e7ed5d1ab3d4abf21f15c8a6cdd  tesseract-5.5.6.tar.gz
7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2  eng.traineddata
d59e53e2bded32f4445f124b4b00240fcac7e8044c003ab822ccb94f0b3db59b  ukr.traineddata
```

```powershell
$env:_CL_="/experimental:deterministic /pathmap:" + $pwd.Path + "=."
$prefix=(Join-Path $pwd 'sdk')
cmake -S leptonica-1.87.0 -B lept -G Ninja -DBUILD_SHARED_LIBS=OFF -DSW_BUILD=OFF -DBUILD_PROG=OFF -DCMAKE_BUILD_TYPE=MinSizeRel -DCMAKE_POLICY_DEFAULT_CMP0091=NEW -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded "-DCMAKE_POLICY_VERSION_MINIMUM=3.5" "-DCMAKE_INSTALL_PREFIX=$prefix" -DENABLE_ZLIB=OFF -DENABLE_PNG=OFF -DENABLE_GIF=OFF -DENABLE_JPEG=OFF -DENABLE_TIFF=OFF -DENABLE_WEBP=OFF -DENABLE_OPENJPEG=OFF
cmake --build lept --clean-first --parallel 3 --target install
$prefix=(Join-Path $pwd 'sdk')
cmake -S tesseract-5.5.6 -B tess -G Ninja "-DCMAKE_PREFIX_PATH=$prefix" "-DCMAKE_INSTALL_PREFIX=$prefix" -DBUILD_SHARED_LIBS=OFF -DWIN32_MT_BUILD=ON -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded -DCMAKE_BUILD_TYPE=MinSizeRel -DBUILD_TRAINING_TOOLS=OFF -DDISABLED_LEGACY_ENGINE=ON -DDISABLE_ARCHIVE=ON -DDISABLE_CURL=ON -DDISABLE_TIFF=ON -DGRAPHICS_DISABLED=ON -DENABLE_NATIVE=OFF -DOPENMP_BUILD=OFF -DINSTALL_CONFIGS=OFF -DENABLE_CCACHE=OFF
cmake --build tess --clean-first --parallel 3 --target libtesseract
Remove-Item Env:_CL_
cl.exe /nologo /std:c++20 /EHsc /O1 /MT /DNDEBUG /D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR /DDISABLED_LEGACY_ENGINE /DGRAPHICS_DISABLED /utf-8 /I tesseract-5.5.6/include /I tess/include /I sdk/include ocr.cpp tess/tesseract55.lib sdk/lib/leptonica-1.87.0.lib /experimental:deterministic "/pathmap:$pwd=." /link /OUT:ocr.exe /OPT:REF /OPT:ICF /Brepro
```

Each bin file is a standalone zlib stream. Compress using this snippet and
place the three results next to this document before building Lunet.

```python
import pathlib, zlib
for src, dst in [('ocr.exe', 'worker'), ('ukr.traineddata', 'ukr'), ('eng.traineddata', 'eng')]:
    pathlib.Path(dst + '.bin').write_bytes(zlib.compress(pathlib.Path(src).read_bytes(), 9))
```

The supplied worker has SHA-256
f59b2ef3a8d118a2cea9baf267886b308b5f7cb56bfe662e855fdc303260a4a3
before compression. Change its extracted name in picture_tools/ocr.rs if
updating the worker. The runtime checks all executable bytes against the
embedded version before each launch.
