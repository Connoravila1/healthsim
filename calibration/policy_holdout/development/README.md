# Development states

Illinois and Missouri are available for diagnosis. They do not count as held-back evidence.

At c503af3 the model predicted a 21.14-point larger 2013–2014 reduction in low-income adult uninsurance in Illinois than Missouri. The measured difference was 4.15 points. Simulated Medicaid coverage in this group in Illinois went from 37.4% to 68.1%, against 34.0% to 40.3% in the ACS. The engine used an estimated participation share as an annual draw, then gave every remaining uninsured resident repeated monthly enrollment chances. The revised engine distinguishes willingness to participate from application completion. SSI enrollment remains automatic.

On the same run the hospital cost differential was inside the registered dollar tolerance in both years. The model nevertheless counted financial assistance from a treating hospital as money collected by that hospital and could credit diverted emergencies to the original facility. The revised engine resolves both accounting errors. A passing aggregate can conceal an error in how care is financed.

The two development-state 2023 observations pass their numerical margins at c503af3. Both comparison groups were already moving differentially during the pre-period. Missouri started Medicaid expansion in 2021. These data cannot establish the unwinding effect on their own. [Development forecasts](https://github.com/Connoravila1/healthsim/actions/runs/47013423114) · [Development observations](https://github.com/Connoravila1/healthsim/actions/runs/47013785586)
