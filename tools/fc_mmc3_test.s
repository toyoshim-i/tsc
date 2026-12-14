; iNES mapper 4, 32 KiB PRG + 8 KiB CHR. Execute in the fixed last bank.
.byte "NES",$1a,2,1,$41,0
.res 8,0
.res $2000,$11
.res $2000,$22
.res $2000,$33
.org $e000
reset:  sei
        cld
        ldx #$ff
        txs
        inx
        stx $e000
        stx $2000
        stx $2001
        stx $4010
        stx $4015
        stx $00
        lda #$40
        sta $4017
        bit $2002
wait1:  bit $2002
        bpl wait1
wait2:  bit $2002
        bpl wait2
        lda #$28
        jsr color
        ; Map R6 into $8000, then move it to $C000.
        lda #6
        sta $8000
        lda #1
        sta $8001
        lda $8000
        cmp #$22
        bne fail
        lda #$46
        sta $8000
        lda $8000
        cmp #$33
        bne fail
        lda $c000
        cmp #$22
        bne fail
        ; With rendering off, use PPUADDR to generate two A12 rises.
        ; The first reloads 1, the second must trigger exactly one IRQ.
        lda #1
        sta $c000
        sta $c001
        sta $e001
        cli
        jsr rise
        lda $00
        bne fail
        jsr rise
        sei
        lda $00
        cmp #1
        bne fail
        lda #$2a
        bne done
fail:   sei
        lda #$16
done:   sta $e000
        jsr color
hold:   jmp hold
irq:    sta $e000
        inc $00
        rti
rise:   lda #$10
        sta $2006
        stx $2006
        nop
        nop
        nop
        nop
        stx $2006
        stx $2006
        rts
color:  ldy #$3f
        sty $2006
        stx $2006
        sta $2007
        stx $2006
        stx $2006
        rts
.res $fffa-*, $ff
.word reset,reset,irq
.res $2000,0
