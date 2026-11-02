######################################################################
#
# DESCRIPTION: CMake package for Carcilator: find_package(verilator) and verilate()
#
# The Rust equivalent of Verilator's CMake integration. Use it as
#
#     find_package(verilator REQUIRED HINTS <dir holding this file>)
#     add_executable(simulator main.cpp)
#     verilate(simulator SOURCES design.sv)
#
# `verilate()` runs the driver (`<dir>/bin/verilator`, a wrapper for `carcilator`) with
# `--exe --build`: the design is elaborated, turned into a Rust crate and built by cargo, with the
# C++ `main` sources of the target consumed by the driver exactly as `--exe` does. The finished
# executable replaces the one the target would have linked (the target keeps its name and
# location), so `cmake --build` leaves `simulator` where a Verilator project would. cargo's
# parallelism and cache replace make's; there are no object files for CMake to track.
#
# Arguments understood: PREFIX, TOP_MODULE, THREADS, DIRECTORY, TRACE, TRACE_VCD, TRACE_FST,
# TRACE_SAIF, TRACE_STRUCTS, COVERAGE, INCLUDE_DIRS, VERILATOR_ARGS, SOURCES. OPT_SLOW, OPT_FAST,
# OPT_GLOBAL, TRACE_THREADS and SYSTEMC have no meaning for a Rust build and are accepted and
# ignored.
#
# This program is free software; you can redistribute it and/or modify it
# under the terms of either the GNU Lesser General Public License Version 3
# or the Perl Artistic License Version 2.0.
# SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#
######################################################################

cmake_minimum_required(VERSION 3.19)

set(VERILATOR_ROOT "${CMAKE_CURRENT_LIST_DIR}" CACHE PATH "VERILATOR_ROOT")

find_program(
    VERILATOR_BIN
    NAMES verilator carcilator
    HINTS ${VERILATOR_ROOT}/bin
    NO_CMAKE_PATH
    NO_CMAKE_ENVIRONMENT_PATH
    NO_CMAKE_SYSTEM_PATH
)

if(NOT VERILATOR_BIN)
    message(FATAL_ERROR "Cannot find the carcilator driver (verilator).")
endif()

set(verilator_FOUND 1)

function(verilate TARGET)
    cmake_parse_arguments(
        VERILATE
        "COVERAGE;SYSTEMC;TRACE_FST;TRACE_SAIF;TRACE_VCD;TRACE;TRACE_STRUCTS"
        "PREFIX;TOP_MODULE;THREADS;TRACE_THREADS;DIRECTORY;OPT_SLOW;OPT_FAST;OPT_GLOBAL"
        "SOURCES;VERILATOR_ARGS;INCLUDE_DIRS"
        ${ARGN}
    )

    if(NOT VERILATE_SOURCES)
        message(FATAL_ERROR "Need at least one source")
    endif()

    if(NOT VERILATE_PREFIX)
        list(GET VERILATE_SOURCES 0 TOPSRC)
        get_filename_component(_SRC_NAME ${TOPSRC} NAME_WE)
        string(MAKE_C_IDENTIFIER V${_SRC_NAME} VERILATE_PREFIX)
    endif()

    set(ARGS ${VERILATE_VERILATOR_ARGS})
    if(VERILATE_TOP_MODULE)
        list(APPEND ARGS --top ${VERILATE_TOP_MODULE})
    endif()
    if(VERILATE_THREADS)
        list(APPEND ARGS --threads ${VERILATE_THREADS})
    endif()
    if(VERILATE_COVERAGE)
        list(APPEND ARGS --coverage)
    endif()
    if(VERILATE_TRACE OR VERILATE_TRACE_VCD)
        list(APPEND ARGS --trace-vcd)
    endif()
    if(VERILATE_TRACE_FST)
        list(APPEND ARGS --trace-fst)
    endif()
    if(VERILATE_TRACE_SAIF)
        list(APPEND ARGS --trace-saif)
    endif()
    if(VERILATE_TRACE_STRUCTS)
        list(APPEND ARGS --trace-structs)
    endif()
    foreach(INC ${VERILATE_INCLUDE_DIRS})
        list(APPEND ARGS -y "${INC}")
    endforeach()

    get_target_property(BINARY_DIR "${TARGET}" BINARY_DIR)
    if(VERILATE_DIRECTORY)
        get_filename_component(VDIR "${VERILATE_DIRECTORY}" ABSOLUTE)
    else()
        set(VDIR "${BINARY_DIR}/CMakeFiles/${TARGET}.dir/${VERILATE_PREFIX}.dir")
    endif()
    # The driver writes into its own directory: the executable it installs there is copied over
    # the target's, which may live in VDIR itself.
    set(CARC_DIR "${VDIR}/carcilator.dir")
    file(MAKE_DIRECTORY "${CARC_DIR}")

    # The target's C++ sources are the user's `main`: the driver consumes them (`--exe`).
    get_target_property(TARGET_SOURCES "${TARGET}" SOURCES)
    set(CXX_SOURCES "")
    foreach(SRC ${TARGET_SOURCES})
        if(SRC MATCHES "\\.(cpp|cc|cxx|c)$")
            get_filename_component(ABS_SRC "${SRC}" ABSOLUTE)
            list(APPEND CXX_SOURCES "${ABS_SRC}")
        endif()
    endforeach()
    # Nothing is compiled by CMake itself: a stub keeps the target an executable.
    file(WRITE "${CARC_DIR}/stub.c" "int main(void) { return 0; }\n")
    set_property(TARGET "${TARGET}" PROPERTY SOURCES "${CARC_DIR}/stub.c")

    set(SRCS "")
    foreach(SRC ${VERILATE_SOURCES})
        get_filename_component(ABS_SRC "${SRC}" ABSOLUTE)
        list(APPEND SRCS "${ABS_SRC}")
    endforeach()

    add_custom_target(
        ${TARGET}_carcilator
        COMMAND
            "${VERILATOR_BIN}" --prefix ${VERILATE_PREFIX} --Mdir "${CARC_DIR}"
            --exe --build ${ARGS} ${CXX_SOURCES} ${SRCS}
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
        COMMENT "carcilator ${VERILATE_PREFIX}"
        VERBATIM
    )
    add_dependencies(${TARGET} ${TARGET}_carcilator)
    add_custom_command(
        TARGET ${TARGET}
        POST_BUILD
        COMMAND
            ${CMAKE_COMMAND} -E copy "${CARC_DIR}/${VERILATE_PREFIX}"
            "$<TARGET_FILE:${TARGET}>"
        VERBATIM
    )
endfunction()
