cmake_minimum_required(VERSION 3.22)
project(fcitx5-shunzhu VERSION 0.1.0 LANGUAGES CXX)

include(GNUInstallDirs)
find_package(Fcitx5Core 5.0.0 REQUIRED)
find_package(Fcitx5Utils 5.0.0 REQUIRED)

if(EXISTS "${FCITX_INSTALL_CMAKECONFIG_DIR}/Fcitx5Utils/Fcitx5CompilerSettings.cmake")
    include("${FCITX_INSTALL_CMAKECONFIG_DIR}/Fcitx5Utils/Fcitx5CompilerSettings.cmake")
else()
    set(CMAKE_CXX_STANDARD 17)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
endif()

# fcitx5 的安裝路徑（Fcitx5Utils 提供；沒有就用一般路徑）
if(NOT FCITX_INSTALL_LIBDIR)
    set(FCITX_INSTALL_LIBDIR "${CMAKE_INSTALL_FULL_LIBDIR}")
endif()
if(NOT FCITX_INSTALL_PKGDATADIR)
    set(FCITX_INSTALL_PKGDATADIR "${CMAKE_INSTALL_FULL_DATADIR}/fcitx5")
endif()

# 用 Corrosion 編 Rust 引擎（shunzhu-ffi 靜態庫）：有裝就用（例如 Flatpak 建置，沒有網路），沒有才下載
find_package(Corrosion QUIET)
if(NOT Corrosion_FOUND)
    include(FetchContent)
    FetchContent_Declare(
        Corrosion
        GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
        GIT_TAG v0.5.2
    )
    FetchContent_MakeAvailable(Corrosion)
endif()
corrosion_import_crate(
    MANIFEST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
    CRATES shunzhu-ffi shunzhu-engine
    CRATE_TYPES staticlib bin
    PROFILE release
)

add_library(shunzhu MODULE src/engine.cpp)
set_target_properties(shunzhu PROPERTIES PREFIX "")
target_include_directories(shunzhu PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../ffi/include")
target_link_libraries(shunzhu PRIVATE Fcitx5::Core Fcitx5::Utils shunzhu_ffi)
install(TARGETS shunzhu DESTINATION "${FCITX_INSTALL_LIBDIR}/fcitx5")

configure_file(data/shunzhu-addon.conf.in "${CMAKE_CURRENT_BINARY_DIR}/shunzhu-addon.conf" @ONLY)
install(FILES "${CMAKE_CURRENT_BINARY_DIR}/shunzhu-addon.conf"
        DESTINATION "${FCITX_INSTALL_PKGDATADIR}/addon" RENAME shunzhu.conf)
install(FILES data/shunzhu.conf DESTINATION "${FCITX_INSTALL_PKGDATADIR}/inputmethod")

# 詞庫與語言模型：建置時編成二進位詞庫 shunzhu.dict（啟動快），只安裝這一個檔
set(SHUNZHU_DATA "${CMAKE_CURRENT_SOURCE_DIR}/../engine/data")
set(SHUNZHU_MODEL_DIR "${SHUNZHU_DATA}" CACHE PATH
    "放 bigram.tsv、unigram.tsv 的目錄（例如解壓縮的開放模型）；沒有就只用詞庫詞頻")
set(dict_inputs "${SHUNZHU_DATA}/mcbopomofo.tsv")
set(compile_args --dict "${SHUNZHU_DATA}/mcbopomofo.tsv")
foreach(f bigram unigram)
    if(EXISTS "${SHUNZHU_MODEL_DIR}/${f}.tsv")
        list(APPEND compile_args --${f} "${SHUNZHU_MODEL_DIR}/${f}.tsv")
        list(APPEND dict_inputs "${SHUNZHU_MODEL_DIR}/${f}.tsv")
    else()
        message(WARNING "${SHUNZHU_MODEL_DIR} 裡沒有 ${f}.tsv，選字準確率會比較低（見 README「語言模型」）")
    endif()
endforeach()
set(SHUNZHU_DICT "${CMAKE_CURRENT_BINARY_DIR}/shunzhu.dict")
add_custom_command(
    OUTPUT "${SHUNZHU_DICT}"
    COMMAND shunzhu-compile ${compile_args} --out "${SHUNZHU_DICT}"
    DEPENDS shunzhu-compile ${dict_inputs}
    COMMENT "編譯二進位詞庫 shunzhu.dict"
    VERBATIM
)
add_custom_target(shunzhu-dict ALL DEPENDS "${SHUNZHU_DICT}")
install(FILES "${SHUNZHU_DICT}" DESTINATION "${FCITX_INSTALL_PKGDATADIR}/shunzhu")
